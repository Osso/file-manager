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
use crate::undo::UndoAction;

mod copy;

use copy::{copy_entry, transfer_dir_contents};

/// High-level transfer operation type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    Copy,
    Move,
}

impl TransferKind {
    pub fn verb_present(self) -> &'static str {
        match self {
            Self::Copy => "Copying",
            Self::Move => "Moving",
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "move",
        }
    }

    fn past_participle(self) -> &'static str {
        match self {
            Self::Copy => "copied",
            Self::Move => "moved",
        }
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
        self.count_skipped(src);
    }

    /// Counts a skipped item, with everything inside it, as done.
    fn count_skipped(&mut self, src: &Path) {
        let (files, bytes) = estimate_totals(&[src.to_path_buf()]);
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
    state.finish(result, undo_for_transfer(kind, done));
}

/// `sources` without repeats and without any path inside another source (a search listing can
/// hold a folder and a file in it): the folder already brings the file along, and moving the
/// folder first would leave the file's own source missing. Paths are compared with their
/// folders' links resolved, so `/link/proj/a` is inside `/real/proj` when `link` leads to
/// `real`; the item itself is not resolved, as a link is transferred as a link.
fn without_nested_sources(sources: Vec<PathBuf>) -> Vec<PathBuf> {
    let resolved = |src: &PathBuf| match (src.parent(), src.file_name()) {
        (Some(parent), Some(name)) => fs::canonicalize(parent)
            .map(|parent| parent.join(name))
            .unwrap_or_else(|_| src.clone()),
        _ => src.clone(),
    };
    let keys: Vec<PathBuf> = sources.iter().map(resolved).collect();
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

/// Copies or moves each source into `dest_dir`, recording the `(source, target)` pairs it wrote
/// (see [`copy_entry`]). An item that fails does not stop the others; the job then fails with
/// every item's error.
fn transfer_sources(
    state: &mut WorkerState,
    sources: &[PathBuf],
    dest_dir: &Path,
    done: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    if !dest_dir.is_dir() {
        return Err(WorkerStop::Failed(format!(
            "Destination folder \"{}\" does not exist.",
            dest_dir.display()
        )));
    }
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
    }
}

/// Moves `src` to `dest` and records each `(source, target)` moved in `written`. A folder
/// moved onto a folder is merged item by item, so what is skipped stays in the source; else
/// one rename, or across filesystems a copy, then the source is deleted (a folder item by item,
/// see [`move_folder_across_devices`]).
fn move_entry(
    state: &mut WorkerState,
    src: &Path,
    dest: &Path,
    written: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    // Each item of a merged folder too: a rename is quick, but there can be many.
    state.check_pause_or_cancel()?;
    let src_is_folder = fs::symlink_metadata(src).is_ok_and(|m| m.is_dir());
    if src_is_folder && dest.is_dir() {
        transfer_dir_contents(state, TransferKind::Move, src, dest, written)?;
        return remove_emptied_source(src);
    }
    match fs::rename(src, dest) {
        Ok(()) => {
            written.push((src.to_path_buf(), dest.to_path_buf()));
            let (sub_files, sub_bytes) = estimate_totals(&[dest.to_path_buf()]);
            state.files_done = state.files_done.saturating_add(sub_files.max(1));
            state.bytes_done = state.bytes_done.saturating_add(sub_bytes);
            state.current_item = src
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            state.emit_progress(TransferStatus::Running, false);
            return Ok(());
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return Err(WorkerStop::Failed(format!(
                "Failed moving \"{}\": {e}",
                src.display()
            )));
        }
        Err(_) => {}
    }
    if src_is_folder {
        return move_folder_across_devices(state, src, dest, written);
    }
    // A socket, FIFO or device is left out by the copy and stays, so it is not recorded.
    copy_entry(state, src, dest, &mut Vec::new())?;
    if fs::symlink_metadata(src).is_ok_and(|m| m.is_file() || m.is_symlink()) {
        fs::remove_file(src).map_err(|e| {
            WorkerStop::Failed(format!(
                "Copied \"{}\" to the destination, but removing the original failed: {e}",
                src.display()
            ))
        })?;
        written.push((src.to_path_buf(), dest.to_path_buf()));
    }
    Ok(())
}

/// Moves folder `src` to the new path `dest` on another filesystem: creates `dest` and moves
/// each item into it, then removes `src`. Once `src` is gone the folder is recorded as one pair;
/// when something stays (left out, or the job failed or was cancelled part way) the items that
/// did move are recorded, so undo can bring them back, and a `dest` nothing reached is removed.
fn move_folder_across_devices(
    state: &mut WorkerState,
    src: &Path,
    dest: &Path,
    written: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    fs::create_dir(dest).map_err(|e| {
        WorkerStop::Failed(format!(
            "Failed creating folder \"{}\": {e}",
            dest.display()
        ))
    })?;
    let mut moved = Vec::new();
    let result = transfer_dir_contents(state, TransferKind::Move, src, dest, &mut moved);
    let removed = fs::remove_dir(src);
    if removed.is_ok() {
        written.push((src.to_path_buf(), dest.to_path_buf()));
    } else if moved.is_empty()
        && let Err(err) = fs::remove_dir(dest)
    {
        eprintln!("Cannot remove the unused folder {}: {err}", dest.display());
    }
    written.extend(removed.is_err().then_some(moved).into_iter().flatten());
    result?;
    match removed {
        Err(e) if e.kind() != std::io::ErrorKind::DirectoryNotEmpty => {
            Err(WorkerStop::Failed(format!(
                "Moved the contents of \"{}\", but removing the folder failed: {e}",
                src.display()
            )))
        }
        _ => Ok(()),
    }
}

/// Removes a source folder whose items were all merged into the target; one that still holds
/// skipped items stays.
fn remove_emptied_source(src: &Path) -> Result<(), WorkerStop> {
    match fs::remove_dir(src) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => Ok(()),
        Err(e) => Err(WorkerStop::Failed(format!(
            "Moved the contents of \"{}\", but removing the folder failed: {e}",
            src.display()
        ))),
    }
}

fn undo_for_transfer(kind: TransferKind, done: Vec<(PathBuf, PathBuf)>) -> Option<UndoAction> {
    if done.is_empty() {
        return None;
    }
    Some(match kind {
        TransferKind::Copy => UndoAction::Copy {
            created: done.into_iter().map(|(_, dest)| dest).collect(),
        },
        TransferKind::Move => UndoAction::Move { pairs: done },
    })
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

    // Moving onto the exact same path is a harmless no-op.
    if kind == TransferKind::Move && src == initial_dest {
        return Ok(None);
    }

    // Copying into the same parent auto-renames to `"name (2).ext"`.
    let target_dest = if kind == TransferKind::Copy && src == initial_dest {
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
            state.count_skipped(src);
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
            state.count_skipped(src);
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
