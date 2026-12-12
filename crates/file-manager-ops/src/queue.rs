use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures_channel::mpsc::UnboundedSender;
use futures_channel::oneshot;
use uuid::Uuid;

use crate::conflict::{
    ConflictDecision, ConflictPrompt, ConflictResolution, unique_keep_both_path,
};
use crate::undo::{ReplacedItem, UndoAction};

mod copy;
mod moving;

use copy::{copy_entry, transfer_dir_contents};
use moving::move_entry;

/// High-level transfer operation type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    Copy,
    Move,
    /// An archive extraction shown in the drawer. Pause does not apply (there is no
    /// progress callback to hold it at); Cancel works.
    Extract,
    /// A `.zip` compression shown in the drawer, like an extraction.
    Compress,
}

impl TransferKind {
    pub fn verb_present(self) -> &'static str {
        match self {
            Self::Copy => "Copying",
            Self::Move => "Moving",
            Self::Extract => "Extracting",
            Self::Compress => "Compressing",
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "move",
            Self::Extract => "extract",
            Self::Compress => "compress",
        }
    }

    fn past_participle(self) -> &'static str {
        match self {
            Self::Copy => "copied",
            Self::Move => "moved",
            // Extraction and compression never run as worker jobs, so a failure note never
            // names them; the drawer title is the only place these variants are spelled out.
            Self::Extract => "extracted",
            Self::Compress => "compressed",
        }
    }

    /// Whether the drawer offers Pause for this kind (archive jobs cannot pause).
    pub fn pausable(self) -> bool {
        !matches!(self, Self::Extract | Self::Compress)
    }
}

/// Lifecycle state of an active or completed transfer job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferStatus {
    Queued,
    Running,
    Paused,
    WaitingConflict,
    Completed,
    Cancelled,
    Failed(String),
}

impl TransferStatus {
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled | Self::Failed(_))
    }
}

/// Immutable progress snapshot pushed to the UI at a controlled cadence.
#[derive(Debug, Clone)]
pub struct TransferSnapshot {
    pub job_id: Uuid,
    pub kind: TransferKind,
    pub title: String,
    pub target_dir: PathBuf,
    pub status: TransferStatus,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub speed_bytes_per_sec: f64,
    pub current_item: String,
    /// Copies whose permission bits the drive refused (vfat, exfat, some FUSE): the files are
    /// there with the drive's default mode. The finished row warns about them.
    pub permissions_not_kept: Vec<PathBuf>,
}

impl TransferSnapshot {
    pub fn fraction(&self) -> f32 {
        if self.bytes_total > 0 {
            (self.bytes_done as f64 / self.bytes_total as f64).clamp(0.0, 1.0) as f32
        } else if self.files_total > 0 {
            (self.files_done as f64 / self.files_total as f64).clamp(0.0, 1.0) as f32
        } else if matches!(self.status, TransferStatus::Completed) {
            1.0
        } else {
            0.0
        }
    }

    /// The warning a finished row shows about permission bits the drive refused, if any: how
    /// many items and one example name. `None` while the job runs (the row shows progress).
    pub fn permissions_not_kept_summary(&self) -> Option<String> {
        if !self.status.is_terminal() || self.permissions_not_kept.is_empty() {
            return None;
        }
        let first = &self.permissions_not_kept[0];
        let example = first
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| first.display().to_string());
        let count = self.permissions_not_kept.len();
        let noun = if count == 1 { "item" } else { "items" };
        Some(format!(
            "Permissions could not be kept for {count} {noun}: \"{example}\""
        ))
    }
}

/// Events streamed from transfer workers to the UI coordinator.
pub enum TransferEvent {
    Progress(TransferSnapshot),
    Conflict(ConflictPrompt),
    Finished {
        snapshot: TransferSnapshot,
        undo_action: Option<UndoAction>,
        left_out: LeftOut,
    },
}

/// Items a job left where they were, to be named when it ends.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LeftOut {
    /// Sockets, FIFOs and devices, which a copy does not read.
    pub special: Vec<PathBuf>,
    /// Destinations where a folder and a file have the same name. Like `cp` and `mv`, a job
    /// never replaces one with the other.
    pub type_clashes: Vec<PathBuf>,
    /// Sources that were gone when their turn came (moved or deleted since they were chosen,
    /// or a stale path on the clipboard). The other items go on.
    pub missing: Vec<PathBuf>,
}

/// Thread-safe handle allowing the UI to pause, resume, or cancel a running transfer job.
#[derive(Default)]
pub struct TransferControl {
    paused: AtomicBool,
    cancelled: AtomicBool,
}

impl TransferControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn toggle_pause(&self) -> bool {
        let prev = self.paused.fetch_xor(true, Ordering::AcqRel);
        !prev
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.paused.store(false, Ordering::Release);
    }
}

/// Spawns an asynchronous buffered copy/move job with conflict prompts, pause/cancel,
/// real EMA throughput tracking, and Undo record generation. Returns the job's queued
/// snapshot; later ones arrive on `event_tx`.
pub fn spawn_transfer_job(
    kind: TransferKind,
    sources: Vec<PathBuf>,
    dest_dir: PathBuf,
    event_tx: UnboundedSender<TransferEvent>,
) -> (TransferSnapshot, Arc<TransferControl>) {
    let job_id = Uuid::new_v4();
    let control = Arc::new(TransferControl::new());
    let control_bg = control.clone();
    let initial = TransferSnapshot {
        job_id,
        kind,
        title: transfer_title(kind, &sources),
        target_dir: dest_dir,
        status: TransferStatus::Queued,
        files_done: 0,
        files_total: sources.len() as u64,
        bytes_done: 0,
        bytes_total: 0,
        speed_bytes_per_sec: 0.0,
        current_item: String::new(),
        permissions_not_kept: Vec::new(),
    };
    let queued = initial.clone();
    std::thread::Builder::new()
        .name(format!("file-manager-xfer-{}", &job_id.to_string()[..8]))
        .spawn(move || run_transfer_worker(queued, sources, control_bg, event_tx))
        .expect("failed to spawn transfer worker thread");

    (initial, control)
}

/// "Copying \"a.txt\"" for one source, "Moving 3 items" for more.
fn transfer_title(kind: TransferKind, sources: &[PathBuf]) -> String {
    match sources {
        [one] => {
            let name = one
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| one.display().to_string());
            format!("{} \"{name}\"", kind.verb_present())
        }
        _ => format!("{} {} items", kind.verb_present(), sources.len()),
    }
}

struct WorkerState {
    job_id: Uuid,
    kind: TransferKind,
    title: String,
    target_dir: PathBuf,
    control: Arc<TransferControl>,
    tx: UnboundedSender<TransferEvent>,
    files_done: u64,
    files_total: u64,
    bytes_done: u64,
    bytes_total: u64,
    ema_speed: f64,
    last_emit: Instant,
    last_bytes: u64,
    current_item: String,
    sticky_conflict: Option<ConflictResolution>,
    left_out: LeftOut,
    /// Destination files overwrites replaced (now in the Trash), for the undo entry.
    replaced: Vec<ReplacedItem>,
    /// Copies whose permission bits the drive refused, for the finished row's warning.
    permissions_not_kept: Vec<PathBuf>,
}

impl WorkerState {
    /// The state of the job `queued` describes, before it copies or moves any of `sources`.
    fn new(
        queued: TransferSnapshot,
        sources: &[PathBuf],
        control: Arc<TransferControl>,
        tx: UnboundedSender<TransferEvent>,
    ) -> Self {
        let (total_files, total_bytes) = estimate_totals(sources);
        Self {
            job_id: queued.job_id,
            kind: queued.kind,
            title: queued.title,
            target_dir: queued.target_dir,
            control,
            tx,
            files_done: 0,
            files_total: total_files.max(sources.len() as u64),
            bytes_done: 0,
            bytes_total: total_bytes,
            ema_speed: 0.0,
            last_emit: Instant::now(),
            last_bytes: 0,
            current_item: String::new(),
            sticky_conflict: None,
            left_out: LeftOut::default(),
            replaced: Vec::new(),
            permissions_not_kept: Vec::new(),
        }
    }

    /// Sends the job's last snapshot, with the status `result` gives, and `undo_action`.
    fn finish(mut self, result: Result<(), WorkerStop>, undo_action: Option<UndoAction>) {
        let status = match result {
            Ok(()) => TransferStatus::Completed,
            Err(WorkerStop::Cancelled) => TransferStatus::Cancelled,
            Err(WorkerStop::Failed(err)) => TransferStatus::Failed(err),
        };
        self.ema_speed = 0.0;
        if status == TransferStatus::Completed {
            // The totals are an estimate taken before the job; a finished job did all of it.
            self.files_done = self.files_total;
            self.bytes_done = self.bytes_total;
        }
        let _ = self.tx.unbounded_send(TransferEvent::Finished {
            snapshot: self.snapshot(status),
            undo_action,
            left_out: self.left_out,
        });
    }

    /// Leaves `src` where it is because `dst` is a folder and `src` is not, or the other way
    /// round.
    fn leave_type_clash(&mut self, src: &Path, dst: &Path) {
        self.left_out.type_clashes.push(dst.to_path_buf());
        self.count_done(src);
    }

    /// Counts the item at `path` (a skipped one, or one moved by a rename), with everything
    /// inside it, as done.
    fn count_done(&mut self, path: &Path) {
        let (files, bytes) = estimate_totals(&[path.to_path_buf()]);
        self.files_done = self.files_done.saturating_add(files.max(1));
        self.bytes_done = self.bytes_done.saturating_add(bytes);
        self.emit_progress(TransferStatus::Running, false);
    }

    fn snapshot(&self, status: TransferStatus) -> TransferSnapshot {
        TransferSnapshot {
            job_id: self.job_id,
            kind: self.kind,
            title: self.title.clone(),
            target_dir: self.target_dir.clone(),
            status,
            files_done: self.files_done,
            files_total: self.files_total,
            bytes_done: self.bytes_done,
            bytes_total: self.bytes_total,
            speed_bytes_per_sec: self.ema_speed,
            current_item: self.current_item.clone(),
            permissions_not_kept: self.permissions_not_kept.clone(),
        }
    }

    fn emit_progress(&mut self, status: TransferStatus, force: bool) {
        let elapsed = self.last_emit.elapsed();
        if !force && elapsed < Duration::from_millis(50) {
            return;
        }
        let secs = elapsed.as_secs_f64();
        if secs > 0.005 {
            let delta = self.bytes_done.saturating_sub(self.last_bytes) as f64;
            let inst_rate = delta / secs;
            self.ema_speed = if self.ema_speed <= 0.0 {
                inst_rate
            } else {
                self.ema_speed * 0.72 + inst_rate * 0.28
            };
        }
        self.last_bytes = self.bytes_done;
        self.last_emit = Instant::now();
        let _ = self
            .tx
            .unbounded_send(TransferEvent::Progress(self.snapshot(status)));
    }

    /// Blocks while paused; returns `Err(Cancelled)` if cancelled.
    fn check_pause_or_cancel(&mut self) -> Result<(), WorkerStop> {
        if self.control.is_cancelled() {
            return Err(WorkerStop::Cancelled);
        }
        if self.control.is_paused() {
            self.ema_speed = 0.0;
            self.emit_progress(TransferStatus::Paused, true);
            while self.control.is_paused() {
                if self.control.is_cancelled() {
                    return Err(WorkerStop::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            self.last_emit = Instant::now();
            self.last_bytes = self.bytes_done;
            self.emit_progress(TransferStatus::Running, true);
        }
        Ok(())
    }

    fn resolve_conflict(
        &mut self,
        src: &Path,
        dst: &Path,
        is_dir: bool,
    ) -> Result<ConflictResolution, WorkerStop> {
        if let Some(sticky) = self.sticky_conflict {
            return Ok(sticky);
        }
        let (resp_tx, resp_rx) = oneshot::channel::<ConflictDecision>();
        let prompt = ConflictPrompt::new(src, dst, is_dir, resp_tx);
        self.ema_speed = 0.0;
        self.emit_progress(TransferStatus::WaitingConflict, true);
        let _ = self.tx.unbounded_send(TransferEvent::Conflict(prompt));

        let decision = futures_executor_block_on_oneshot(resp_rx, &self.control)?;
        if decision.apply_to_all && decision.resolution != ConflictResolution::Cancel {
            self.sticky_conflict = Some(decision.resolution);
        }
        if decision.resolution == ConflictResolution::Cancel {
            return Err(WorkerStop::Cancelled);
        }
        self.last_emit = Instant::now();
        self.last_bytes = self.bytes_done;
        self.emit_progress(TransferStatus::Running, true);
        Ok(decision.resolution)
    }
}

#[derive(Debug)]
enum WorkerStop {
    Cancelled,
    Failed(String),
}

fn futures_executor_block_on_oneshot(
    mut rx: oneshot::Receiver<ConflictDecision>,
    control: &TransferControl,
) -> Result<ConflictDecision, WorkerStop> {
    loop {
        if control.is_cancelled() {
            return Err(WorkerStop::Cancelled);
        }
        match rx.try_recv() {
            Ok(Some(dec)) => return Ok(dec),
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => return Err(WorkerStop::Cancelled),
        }
    }
}

fn run_transfer_worker(
    queued: TransferSnapshot,
    sources: Vec<PathBuf>,
    control: Arc<TransferControl>,
    tx: UnboundedSender<TransferEvent>,
) {
    let sources = without_nested_sources(sources);
    let (kind, dest_dir) = (queued.kind, queued.target_dir.clone());
    let mut state = WorkerState::new(queued, &sources, control, tx);
    state.emit_progress(TransferStatus::Running, true);
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
    let result = transfer_sources(&mut state, &sources, &dest_dir, &mut done);
    // A cancelled or failed job can still undo the items it finished.
    let undo_action = undo_for_transfer(kind, done, std::mem::take(&mut state.replaced));
    state.finish(result, undo_action);
}

/// `sources` without repeats and without any path inside another source (a search listing can
/// hold a folder and a file in it): the folder already brings the file along, and moving the
/// folder first would leave the file's own source missing. Paths are compared with their
/// folders' links resolved, so `/link/proj/a` is inside `/real/proj` when `link` leads to
/// `real`; the item itself is not resolved, as a link is transferred as a link.
fn without_nested_sources(sources: Vec<PathBuf>) -> Vec<PathBuf> {
    let keys: Vec<PathBuf> = sources.iter().map(|src| with_real_parent(src)).collect();
    let all: std::collections::HashSet<&Path> = keys.iter().map(PathBuf::as_path).collect();
    let mut seen = std::collections::HashSet::new();
    sources
        .into_iter()
        .zip(&keys)
        .filter(|(_, key)| !key.ancestors().skip(1).any(|dir| all.contains(dir)))
        .filter(|(_, key)| seen.insert(*key))
        .map(|(src, _)| src)
        .collect()
}

/// `path` with its folder's links resolved but not the item itself (a link is transferred as a
/// link); `path` unchanged when its folder cannot be resolved.
fn with_real_parent(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => fs::canonicalize(parent)
            .map(|parent| parent.join(name))
            .unwrap_or_else(|_| path.to_path_buf()),
        _ => path.to_path_buf(),
    }
}

/// Check at drop time and again when the job starts. A lookup error does not
/// necessarily mean the folder is gone.
pub fn check_transfer_destination(path: &Path) -> Result<(), String> {
    let name = path.display();
    match fs::metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(format!("Destination \"{name}\" is not a folder.")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("Destination folder \"{name}\" does not exist."))
        }
        Err(err) => Err(format!("Cannot access destination \"{name}\": {err}")),
    }
}

/// Copies or moves each source into `dest_dir`, recording the `(source, target)` pairs it wrote
/// (see [`copy_entry`]). An item that fails does not stop the others; the job then fails with
/// every item's error.
fn transfer_sources(
    state: &mut WorkerState,
    sources: &[PathBuf],
    dest_dir: &Path,
    done: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    check_transfer_destination(dest_dir).map_err(WorkerStop::Failed)?;
    if let [only] = sources {
        return transfer_source(state, only, dest_dir, done);
    }
    let mut failures = Vec::new();
    for src in sources {
        match transfer_source(state, src, dest_dir, done) {
            Ok(()) => {}
            // An error may name only the destination; each line starts with its item.
            Err(WorkerStop::Failed(err)) => failures.push(format!("\"{}\": {err}", src.display())),
            Err(stop) => return Err(stop),
        }
    }
    if failures.is_empty() {
        return Ok(());
    }
    Err(WorkerStop::Failed(format!(
        "{} of {} items could not be {}: {}",
        failures.len(),
        sources.len(),
        state.kind.past_participle(),
        failures.join("; ")
    )))
}

/// Copies or moves one source into `dest_dir` (see [`transfer_sources`]).
fn transfer_source(
    state: &mut WorkerState,
    src: &Path,
    dest_dir: &Path,
    done: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    let kind = state.kind;
    let Some(final_dest) = resolve_transfer_target(state, kind, src, dest_dir)? else {
        return Ok(());
    };
    match kind {
        TransferKind::Move => move_entry(state, src, &final_dest, done),
        TransferKind::Copy => copy_entry(state, src, &final_dest, done),
        TransferKind::Extract | TransferKind::Compress => Err(WorkerStop::Failed(
            "Archive jobs run outside the transfer worker.".to_string(),
        )),
    }
}

fn undo_for_transfer(
    kind: TransferKind,
    done: Vec<(PathBuf, PathBuf)>,
    replaced: Vec<ReplacedItem>,
) -> Option<UndoAction> {
    if done.is_empty() && replaced.is_empty() {
        return None;
    }
    Some(match kind {
        TransferKind::Copy => UndoAction::Copy {
            created: done.into_iter().map(|(_, dest)| dest).collect(),
            replaced,
            created_trash_ids: Vec::new(),
        },
        TransferKind::Move => UndoAction::Move {
            pairs: done,
            replaced,
        },
        TransferKind::Extract | TransferKind::Compress => return None,
    })
}

/// Trashes the file at `dst` that an overwrite is about to replace, recording it in the
/// worker state for undo; a destination with nothing there is left alone. Returns the
/// path the Trash recorded, to use as the destination from here on. When the Trash
/// refuses, the item fails and nothing is replaced.
fn trash_overwritten(state: &mut WorkerState, dst: &Path) -> Result<PathBuf, WorkerStop> {
    if fs::symlink_metadata(dst).is_err() {
        return Ok(dst.to_path_buf());
    }
    crate::undo::trash_replaced(dst, &mut state.replaced).map_err(WorkerStop::Failed)
}

/// Where `src` goes in `dest_dir`, or `None` when it is left out (gone, a type clash, skipped,
/// or a move onto itself).
fn resolve_transfer_target(
    state: &mut WorkerState,
    kind: TransferKind,
    src: &Path,
    dest_dir: &Path,
) -> Result<Option<PathBuf>, WorkerStop> {
    state.check_pause_or_cancel()?;
    let Some(name) = src.file_name() else {
        return Ok(None);
    };
    let initial_dest = dest_dir.join(name);
    let Some(src_meta) = inspect_source(state, src)? else {
        return Ok(None);
    };
    let is_dir = src_meta.is_dir();

    // Guard against copying or moving a directory inside itself, also through a linked folder.
    if is_dir && real_path(dest_dir)?.starts_with(real_path(src)?) {
        return Err(WorkerStop::Failed(format!(
            "Cannot {} \"{}\" into itself.",
            kind.verb(),
            src.display()
        )));
    }

    // The same entry, also through a linked folder: moving is a harmless no-op, copying
    // auto-renames to `"name (2).ext"`.
    let onto_itself = with_real_parent(src) == with_real_parent(&initial_dest);
    if kind == TransferKind::Move && onto_itself {
        return Ok(None);
    }
    let target_dest = if kind == TransferKind::Copy && onto_itself {
        unique_keep_both_path(&initial_dest)
    } else {
        initial_dest
    };

    // A link at the target is taken even when it dangles; a link to a folder counts as a folder.
    if fs::symlink_metadata(&target_dest).is_err() {
        return Ok(Some(target_dest));
    }
    if is_dir != target_dest.is_dir() {
        state.leave_type_clash(src, &target_dest);
        return Ok(None);
    }
    if is_dir {
        merge_target(kind, src, target_dest).map(Some)
    } else {
        resolve_file_clash(state, src, target_dest)
    }
}

/// The metadata of `src`; `None` (counted as skipped and named as missing) when it is gone.
fn inspect_source(state: &mut WorkerState, src: &Path) -> Result<Option<fs::Metadata>, WorkerStop> {
    match fs::symlink_metadata(src) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            state.left_out.missing.push(src.to_path_buf());
            state.count_done(src);
            Ok(None)
        }
        Err(e) => Err(WorkerStop::Failed(format!(
            "Cannot inspect \"{}\": {e}",
            src.display()
        ))),
    }
}

/// Folder `src` onto the existing folder `target`: merged, with conflicts resolved per file
/// inside, unless `target` is a link that leads back into `src` (a merge into itself).
fn merge_target(kind: TransferKind, src: &Path, target: PathBuf) -> Result<PathBuf, WorkerStop> {
    if real_path(&target)?.starts_with(real_path(src)?) {
        return Err(WorkerStop::Failed(format!(
            "Cannot {} \"{}\" into itself: \"{}\" leads back to it.",
            kind.verb(),
            src.display(),
            target.display()
        )));
    }
    Ok(target)
}

/// File `src` onto the existing file or link `target`: asks how to resolve the clash.
fn resolve_file_clash(
    state: &mut WorkerState,
    src: &Path,
    target: PathBuf,
) -> Result<Option<PathBuf>, WorkerStop> {
    match state.resolve_conflict(src, &target, false)? {
        // A file or link replaces a file or link in one rename once it is complete.
        ConflictResolution::Overwrite => Ok(Some(target)),
        ConflictResolution::Skip => {
            state.count_done(src);
            Ok(None)
        }
        ConflictResolution::KeepBoth => Ok(Some(unique_keep_both_path(&target))),
        ConflictResolution::Cancel => Err(WorkerStop::Cancelled),
    }
}

/// `path` with every link resolved.
fn real_path(path: &Path) -> Result<PathBuf, WorkerStop> {
    fs::canonicalize(path)
        .map_err(|e| WorkerStop::Failed(format!("Cannot resolve \"{}\": {e}", path.display())))
}

fn estimate_totals(paths: &[PathBuf]) -> (u64, u64) {
    let mut files = 0u64;
    let mut bytes = 0u64;
    let mut stack: Vec<PathBuf> = paths.to_vec();

    while let Some(cur) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&cur) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            files += 1;
        } else if meta.is_dir() {
            if let Ok(rd) = fs::read_dir(&cur) {
                for entry in rd.flatten() {
                    stack.push(entry.path());
                }
            }
        } else {
            files += 1;
            bytes = bytes.saturating_add(meta.len());
        }
    }
    (files, bytes)
}

#[cfg(test)]
mod tests;
