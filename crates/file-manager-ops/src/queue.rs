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
/// real EMA throughput tracking, and Undo record generation.
pub fn spawn_transfer_job(
    kind: TransferKind,
    sources: Vec<PathBuf>,
    dest_dir: PathBuf,
    event_tx: UnboundedSender<TransferEvent>,
) -> (Uuid, Arc<TransferControl>) {
    let job_id = Uuid::new_v4();
    let control = Arc::new(TransferControl::new());
    let control_bg = control.clone();

    let title = if sources.len() == 1 {
        let name = sources[0]
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| sources[0].display().to_string());
        format!("{} \"{name}\"", kind.verb_present())
    } else {
        format!("{} {} items", kind.verb_present(), sources.len())
    };

    let initial = TransferSnapshot {
        job_id,
        kind,
        title: title.clone(),
        target_dir: dest_dir.clone(),
        status: TransferStatus::Queued,
        files_done: 0,
        files_total: sources.len() as u64,
        bytes_done: 0,
        bytes_total: 0,
        speed_bytes_per_sec: 0.0,
        current_item: String::new(),
    };
    let _ = event_tx.unbounded_send(TransferEvent::Progress(initial));

    std::thread::Builder::new()
        .name(format!("file-manager-xfer-{}", &job_id.to_string()[..8]))
        .spawn(move || {
            run_transfer_worker(job_id, kind, title, sources, dest_dir, control_bg, event_tx);
        })
        .expect("failed to spawn transfer worker thread");

    (job_id, control)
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
    job_id: Uuid,
    kind: TransferKind,
    title: String,
    sources: Vec<PathBuf>,
    dest_dir: PathBuf,
    control: Arc<TransferControl>,
    tx: UnboundedSender<TransferEvent>,
) {
    let sources = without_nested_sources(sources);
    let (total_files, total_bytes) = estimate_totals(&sources);
    let mut state = WorkerState {
        job_id,
        kind,
        title,
        target_dir: dest_dir.clone(),
        control,
        tx: tx.clone(),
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
    };

    state.emit_progress(TransferStatus::Running, true);

    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
    let result = transfer_sources(&mut state, &sources, &dest_dir, &mut done);
    let status = match result {
        Ok(()) => TransferStatus::Completed,
        Err(WorkerStop::Cancelled) => TransferStatus::Cancelled,
        Err(WorkerStop::Failed(err)) => TransferStatus::Failed(err),
    };
    // A cancelled or failed job can still undo the items it finished.
    let undo_action = undo_for_transfer(kind, done);

    state.ema_speed = 0.0;
    if status == TransferStatus::Completed {
        // The totals are an estimate taken before the job; a finished job did all of it.
        state.files_done = state.files_total;
        state.bytes_done = state.bytes_total;
    }
    let final_snap = state.snapshot(status);
    let _ = tx.unbounded_send(TransferEvent::Finished {
        snapshot: final_snap,
        undo_action,
        left_out: state.left_out,
    });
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

/// Copies `src` to `dst`, recording each `(source, target)` it wrote in `written`: a folder it
/// created, a file or a link. A folder that already existed (a merge) is not recorded, only
/// what was written into it, so undo never removes files that were there before. A link is
/// copied as a link, like `cp -r`. A socket, FIFO or device is left out (reading a FIFO would
/// wait forever) and named when the job ends.
fn copy_entry(
    state: &mut WorkerState,
    src: &Path,
    dst: &Path,
    written: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    state.check_pause_or_cancel()?;
    let meta = fs::symlink_metadata(src)
        .map_err(|e| WorkerStop::Failed(format!("Failed inspecting \"{}\": {e}", src.display())))?;

    if meta.is_dir() {
        // As in `resolve_transfer_target`: a link to a folder is merged into.
        let merging = dst.is_dir();
        fs::create_dir_all(dst).map_err(|e| {
            WorkerStop::Failed(format!("Failed creating folder \"{}\": {e}", dst.display()))
        })?;
        if merging {
            return transfer_dir_contents(state, TransferKind::Copy, src, dst, written);
        }
        // A new folder is recorded as a whole, even when the copy stops part way.
        written.push((src.to_path_buf(), dst.to_path_buf()));
        transfer_dir_contents(state, TransferKind::Copy, src, dst, &mut Vec::new())
    } else if meta.is_symlink() {
        copy_link(state, src, dst)?;
        written.push((src.to_path_buf(), dst.to_path_buf()));
        Ok(())
    } else if meta.is_file() {
        copy_file_chunked(state, src, dst)?;
        written.push((src.to_path_buf(), dst.to_path_buf()));
        Ok(())
    } else {
        state.left_out.special.push(src.to_path_buf());
        state.count_skipped(src);
        Ok(())
    }
}

/// Creates at `dst` a link with the same target text as the link `src`. Like a file, it is made
/// beside `dst` and renamed over it, so a file or link already there is replaced, not followed.
fn copy_link(state: &mut WorkerState, src: &Path, dst: &Path) -> Result<(), WorkerStop> {
    let target = fs::read_link(src).map_err(|e| {
        WorkerStop::Failed(format!("Failed reading link \"{}\": {e}", src.display()))
    })?;
    let part = partial_path(dst);
    std::os::unix::fs::symlink(&target, &part)
        .and_then(|()| fs::rename(&part, dst))
        .map_err(|e| {
            if let Err(err) = fs::remove_file(&part)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!("Cannot remove the partial link {}: {err}", part.display());
            }
            WorkerStop::Failed(format!("Failed creating link \"{}\": {e}", dst.display()))
        })?;
    state.files_done = state.files_done.saturating_add(1);
    state.emit_progress(TransferStatus::Running, false);
    Ok(())
}

/// Copies or moves the entries of folder `src` into the existing folder `dst`, asking about
/// each file that is already there.
fn transfer_dir_contents(
    state: &mut WorkerState,
    kind: TransferKind,
    src: &Path,
    dst: &Path,
    written: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    let transfer = |state: &mut WorkerState,
                    from: &Path,
                    to: &Path,
                    written: &mut Vec<(PathBuf, PathBuf)>| match kind {
        TransferKind::Copy => copy_entry(state, from, to, written),
        TransferKind::Move => move_entry(state, from, to, written),
    };
    let entries = fs::read_dir(src).map_err(|e| {
        WorkerStop::Failed(format!("Failed listing folder \"{}\": {e}", src.display()))
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| {
            WorkerStop::Failed(format!(
                "Failed reading entry in \"{}\": {e}",
                src.display()
            ))
        })?;
        let child_src = entry.path();
        if let Some(target) = child_target(state, &child_src, dst.join(entry.file_name()))? {
            transfer(state, &child_src, &target, written)?;
        }
    }
    Ok(())
}

/// Where a folder's child `src` goes when the folder is merged into one at `planned`'s
/// parent: `planned` when free or a folder to merge into, the conflict prompt's answer for a
/// file there, `None` (left out) for a file/folder mismatch or a skip.
fn child_target(
    state: &mut WorkerState,
    src: &Path,
    planned: PathBuf,
) -> Result<Option<PathBuf>, WorkerStop> {
    let is_folder = fs::symlink_metadata(src).is_ok_and(|m| m.is_dir());
    if fs::symlink_metadata(&planned).is_err() {
        return Ok(Some(planned));
    }
    if is_folder != planned.is_dir() {
        state.leave_type_clash(src, &planned);
        return Ok(None);
    }
    if is_folder {
        return Ok(Some(planned));
    }
    resolve_file_clash(state, src, planned)
}

/// Copies one file; on failure or cancel the partial target is removed.
fn copy_file_chunked(state: &mut WorkerState, src: &Path, dst: &Path) -> Result<(), WorkerStop> {
    state.current_item = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| src.display().to_string());
    state.emit_progress(TransferStatus::Running, false);

    let mut reader = File::open(src)
        .map_err(|e| WorkerStop::Failed(format!("Failed opening \"{}\": {e}", src.display())))?;
    // Written beside the target, then renamed over it: a file or link already there stays
    // untouched until the copy is complete (a link is replaced, not written through).
    let part = partial_path(dst);
    let mut writer = File::create(&part)
        .map_err(|e| WorkerStop::Failed(format!("Failed creating \"{}\": {e}", dst.display())))?;
    let copied = stream_file(state, src, dst, &mut reader, &mut writer)
        .and_then(|()| keep_permissions(&reader, &writer, dst))
        .and_then(|()| {
            fs::rename(&part, dst).map_err(|e| {
                WorkerStop::Failed(format!("Failed writing \"{}\": {e}", dst.display()))
            })
        });
    if copied.is_err() {
        drop(writer);
        if let Err(err) = fs::remove_file(&part) {
            eprintln!("Cannot remove the partial copy {}: {err}", part.display());
        }
    }
    copied?;
    state.files_done = state.files_done.saturating_add(1);
    state.emit_progress(TransferStatus::Running, false);
    Ok(())
}

/// A hidden sibling of `dst` that a copy is written to before it replaces `dst`. It does not
/// repeat the name, so it fits wherever a 255-byte name does.
fn partial_path(dst: &Path) -> PathBuf {
    dst.with_file_name(format!(".file-manager-{}.part", Uuid::new_v4().simple()))
}

/// Gives the copy the source's permission bits (an executable stays executable). A filesystem
/// without Unix permissions (vfat, exfat) refuses that; the copy is kept and it is logged.
fn keep_permissions(reader: &File, writer: &File, dst: &Path) -> Result<(), WorkerStop> {
    let permissions = reader
        .metadata()
        .map_err(|e| WorkerStop::Failed(format!("Failed reading \"{}\": {e}", dst.display())))?
        .permissions();
    if let Err(err) = writer.set_permissions(permissions) {
        eprintln!("Cannot copy permissions to {}: {err}", dst.display());
    }
    Ok(())
}

/// Copies `reader` into `writer` in chunks, honouring pause and cancel.
fn stream_file(
    state: &mut WorkerState,
    src: &Path,
    dst: &Path,
    reader: &mut File,
    writer: &mut File,
) -> Result<(), WorkerStop> {
    const CHUNK_SIZE: usize = 1024 * 1024; // 1 MiB buffered stream

    let mut buf = vec![0u8; CHUNK_SIZE];
    loop {
        state.check_pause_or_cancel()?;
        let read = reader.read(&mut buf).map_err(|e| {
            WorkerStop::Failed(format!("Failed reading \"{}\": {e}", src.display()))
        })?;
        if read == 0 {
            break;
        }
        writer.write_all(&buf[..read]).map_err(|e| {
            WorkerStop::Failed(format!("Failed writing \"{}\": {e}", dst.display()))
        })?;
        state.bytes_done = state.bytes_done.saturating_add(read as u64);
        state.emit_progress(TransferStatus::Running, false);
    }

    writer
        .flush()
        .map_err(|e| WorkerStop::Failed(format!("Failed flushing \"{}\": {e}", dst.display())))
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
mod tests {
    use super::*;
    use futures_channel::mpsc::unbounded;

    #[test]
    fn copies_moves_and_resolves_keep_both_conflicts() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src_dir = root.join("src");
        let dst_dir = root.join("dst");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();

        let src_file = src_dir.join("sample.txt");
        fs::write(&src_file, b"payload-12345").unwrap();
        fs::write(dst_dir.join("sample.txt"), b"existing").unwrap();

        let (tx, mut rx) = unbounded();
        let (_id, _ctrl) = spawn_transfer_job(
            TransferKind::Copy,
            vec![src_file.clone()],
            dst_dir.clone(),
            tx,
        );

        let mut finished_ok = false;
        let mut got_conflict = false;
        while let Ok(Some(ev)) = wait_event(&mut rx) {
            match ev {
                TransferEvent::Conflict(mut prompt) => {
                    got_conflict = true;
                    prompt.respond(ConflictDecision {
                        resolution: ConflictResolution::KeepBoth,
                        apply_to_all: false,
                    });
                }
                TransferEvent::Finished { snapshot, .. } => {
                    finished_ok = matches!(snapshot.status, TransferStatus::Completed);
                    break;
                }
                TransferEvent::Progress(_) => {}
            }
        }

        assert!(got_conflict);
        assert!(finished_ok);
        assert_eq!(fs::read(dst_dir.join("sample.txt")).unwrap(), b"existing");
        assert_eq!(
            fs::read(dst_dir.join("sample (2).txt")).unwrap(),
            b"payload-12345"
        );

        let _ = fs::remove_dir_all(&root);
    }

    fn run_to_finish(
        kind: TransferKind,
        sources: Vec<PathBuf>,
        dst_dir: PathBuf,
    ) -> (TransferSnapshot, Option<UndoAction>) {
        let (tx, mut rx) = unbounded();
        spawn_transfer_job(kind, sources, dst_dir, tx);
        while let Ok(Some(ev)) = wait_event(&mut rx) {
            if let TransferEvent::Finished {
                snapshot,
                undo_action,
                ..
            } = ev
            {
                return (snapshot, undo_action);
            }
        }
        panic!("transfer did not finish");
    }

    #[test]
    fn an_item_that_fails_does_not_stop_the_others() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = std::env::temp_dir().join(format!("fm_item_fail_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let locked = src.join("locked");
        fs::create_dir_all(locked.join("inner")).unwrap();
        fs::write(src.join("a.txt"), b"a").unwrap();
        fs::write(src.join("b.txt"), b"b").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let dst = root.join("dst");
        fs::create_dir_all(&dst).unwrap();

        let (snapshot, undo) = run_to_finish(
            TransferKind::Copy,
            vec![src.join("a.txt"), locked.clone(), src.join("b.txt")],
            dst.clone(),
        );
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        let copied_a = fs::read(dst.join("a.txt"));
        let copied_b = fs::read(dst.join("b.txt"));
        let _ = fs::remove_dir_all(&root);

        assert_eq!(copied_a.unwrap(), b"a");
        assert_eq!(copied_b.unwrap(), b"b");
        let TransferStatus::Failed(err) = snapshot.status else {
            panic!("expected a failure, got {:?}", snapshot.status);
        };
        let failed_item = format!(
            "1 of 3 items could not be copied: \"{}\": ",
            locked.display()
        );
        assert!(err.starts_with(&failed_item), "{err}");
        assert!(err.contains("locked"), "{err}");
        assert!(undo.is_some(), "the copied files can be undone");
    }

    fn mkfifo(path: &Path) {
        let status = std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn a_copy_keeps_links_as_links_and_leaves_out_fifos() {
        use std::os::unix::fs::symlink;
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_special_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("a.txt"), b"a").unwrap();
        symlink("a.txt", src.join("file-link")).unwrap();
        symlink(&root, src.join("folder-link")).unwrap();
        mkfifo(&src.join("sub/pipe"));

        let (tx, mut rx) = unbounded();
        spawn_transfer_job(TransferKind::Copy, vec![src.clone()], dst.clone(), tx);
        let (snapshot, left_out) = loop {
            match wait_event(&mut rx) {
                Ok(Some(TransferEvent::Finished {
                    snapshot, left_out, ..
                })) => break (snapshot, left_out),
                Ok(Some(_)) => {}
                other => panic!("transfer did not finish: {:?}", other.is_ok()),
            }
        };

        assert_eq!(snapshot.status, TransferStatus::Completed);
        let copy = dst.join("src");
        assert_eq!(
            fs::read_link(copy.join("file-link")).unwrap(),
            Path::new("a.txt")
        );
        assert_eq!(fs::read_link(copy.join("folder-link")).unwrap(), root);
        assert!(copy.join("sub").is_dir());
        assert!(fs::symlink_metadata(copy.join("sub/pipe")).is_err());
        assert_eq!(left_out.special, vec![src.join("sub/pipe")]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_and_a_file_with_the_same_name_are_left_as_they_are() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_clash_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("x")).unwrap();
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(dst.join("sub/z")).unwrap();
        fs::write(src.join("x/inner.txt"), b"in").unwrap();
        fs::write(src.join("sub/z"), b"file z").unwrap();
        fs::write(src.join("sub/w"), b"w").unwrap();
        fs::write(src.join("y"), b"y").unwrap();
        fs::write(dst.join("x"), b"file x").unwrap();
        fs::write(dst.join("sub/z/keep.txt"), b"keep").unwrap();

        let (tx, mut rx) = unbounded();
        let sources = vec![src.join("x"), src.join("sub"), src.join("y")];
        spawn_transfer_job(TransferKind::Move, sources, dst.clone(), tx);
        let (snapshot, left_out) = loop {
            match wait_event(&mut rx) {
                Ok(Some(TransferEvent::Finished {
                    snapshot, left_out, ..
                })) => break (snapshot, left_out),
                Ok(Some(_)) => {}
                other => panic!("transfer did not finish: {:?}", other.is_ok()),
            }
        };

        assert_eq!(snapshot.status, TransferStatus::Completed);
        assert_eq!(
            left_out.type_clashes,
            vec![dst.join("x"), dst.join("sub/z")]
        );
        assert_eq!(fs::read(dst.join("x")).unwrap(), b"file x");
        assert_eq!(fs::read(dst.join("sub/z/keep.txt")).unwrap(), b"keep");
        assert_eq!(fs::read(dst.join("sub/w")).unwrap(), b"w");
        assert_eq!(fs::read(dst.join("y")).unwrap(), b"y");
        assert!(src.join("x/inner.txt").exists() && src.join("sub/z").exists());
        assert_eq!(snapshot.files_done, snapshot.files_total);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_is_not_merged_into_itself_through_a_link_at_the_target() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_loop_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("a/proj")).unwrap();
        fs::create_dir_all(root.join("b")).unwrap();
        fs::write(root.join("a/proj/data.txt"), b"keep me").unwrap();
        std::os::unix::fs::symlink(root.join("a/proj"), root.join("b/proj")).unwrap();

        let (tx, mut rx) = unbounded();
        spawn_transfer_job(
            TransferKind::Copy,
            vec![root.join("a/proj")],
            root.join("b"),
            tx,
        );
        let status = loop {
            match wait_event(&mut rx) {
                Ok(Some(TransferEvent::Finished { snapshot, .. })) => break snapshot.status,
                Ok(Some(_)) => {}
                other => panic!("transfer did not finish: {:?}", other.is_ok()),
            }
        };
        let data = fs::read(root.join("a/proj/data.txt")).unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert!(
            matches!(status, TransferStatus::Failed(ref e) if e.contains("into itself")),
            "{status:?}"
        );
        assert_eq!(data, b"keep me");
    }

    #[test]
    fn a_file_with_the_longest_allowed_name_is_copied() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_long_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        let name = "n".repeat(255);
        fs::write(src.join(&name), b"long").unwrap();

        let (snapshot, _) = run_to_finish(TransferKind::Copy, vec![src.join(&name)], dst.clone());

        assert_eq!(snapshot.status, TransferStatus::Completed);
        assert_eq!(fs::read(dst.join(&name)).unwrap(), b"long");
        fs::remove_dir_all(&root).unwrap();
    }

    /// A move to another filesystem (here `/dev/shm`, a tmpfs) moves what it can of a folder
    /// that holds a FIFO: the FIFO and its folder stay, and undo brings back what moved.
    #[test]
    fn a_move_across_filesystems_records_what_moved_when_a_fifo_stays() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_xdev_{}", std::process::id()));
        let dst =
            Path::new("/dev/shm").join(format!("file_manager_queue_xdev_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&dst);
        let src = root.join("tree");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(src.join("whole")).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("data.txt"), b"d").unwrap();
        fs::write(src.join("whole/f.txt"), b"f").unwrap();
        mkfifo(&src.join("sub/pipe"));

        let (tx, mut rx) = unbounded();
        spawn_transfer_job(TransferKind::Move, vec![src.clone()], dst.clone(), tx);
        let (snapshot, undo, left_out) = loop {
            match wait_event(&mut rx) {
                Ok(Some(TransferEvent::Finished {
                    snapshot,
                    undo_action,
                    left_out,
                })) => break (snapshot, undo_action, left_out),
                Ok(Some(_)) => {}
                other => panic!("transfer did not finish: {:?}", other.is_ok()),
            }
        };
        let moved = dst.join("tree");
        let after_move = (
            fs::read(moved.join("data.txt")).ok(),
            fs::read(moved.join("whole/f.txt")).ok(),
            moved.join("sub").exists(),
            src.join("data.txt").exists() || src.join("whole").exists(),
        );
        let undone = undo.clone().map(|action| {
            let mut history = crate::UndoHistory::default();
            history.push(action);
            history.undo()
        });
        let after_undo = (
            fs::read(src.join("data.txt")).ok(),
            fs::read(src.join("whole/f.txt")).ok(),
        );
        let _ = fs::remove_dir_all(&dst);
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(snapshot.status, TransferStatus::Completed);
        assert_eq!(left_out.special, vec![src.join("sub/pipe")]);
        assert_eq!(
            after_move,
            (Some(b"d".to_vec()), Some(b"f".to_vec()), false, false),
            "moved: data.txt and whole/; no empty sub/ at the destination"
        );
        assert!(matches!(undone, Some(Ok(_))), "{undo:?}");
        assert_eq!(after_undo, (Some(b"d".to_vec()), Some(b"f".to_vec())));
    }

    /// A file selected through a linked folder (`alias/proj/f.txt`, `alias` leading to `real`)
    /// is inside the selected `real/proj`: copied once, with its folder.
    #[test]
    fn a_source_inside_another_source_through_a_link_is_copied_once() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_alias_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("real/proj")).unwrap();
        fs::create_dir_all(root.join("dst")).unwrap();
        fs::write(root.join("real/proj/f.txt"), b"f").unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("alias")).unwrap();

        let sources = vec![root.join("real/proj"), root.join("alias/proj/f.txt")];
        let (snapshot, undo) = run_to_finish(TransferKind::Copy, sources, root.join("dst"));
        let mut names: Vec<String> = fs::read_dir(root.join("dst"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(snapshot.status, TransferStatus::Completed);
        assert_eq!(names, ["proj"]);
        assert!(
            matches!(&undo, Some(UndoAction::Copy { created }) if created.len() == 1),
            "{undo:?}"
        );
    }

    #[test]
    fn a_source_inside_another_source_moves_once_with_its_folder() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_nested_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("folder")).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("folder/inner.txt"), b"in").unwrap();
        fs::write(src.join("after.txt"), b"after").unwrap();

        let sources = vec![
            src.join("folder"),
            src.join("folder/inner.txt"),
            src.join("after.txt"),
            src.join("after.txt"),
        ];
        let (snapshot, _) = run_to_finish(TransferKind::Move, sources, dst.clone());

        assert_eq!(snapshot.status, TransferStatus::Completed);
        assert_eq!(fs::read(dst.join("folder/inner.txt")).unwrap(), b"in");
        assert_eq!(fs::read(dst.join("after.txt")).unwrap(), b"after");
        assert!(!dst.join("inner.txt").exists());
        assert_eq!(fs::read_dir(&src).unwrap().count(), 0);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn copying_onto_a_link_asks_and_replaces_the_link_not_its_target() {
        use std::os::unix::fs::symlink;
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_link_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, dst, outside) = (root.join("src"), root.join("dst"), root.join("outside"));
        for dir in [&src, &dst, &outside] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(src.join("dangling.txt"), b"one").unwrap();
        fs::write(src.join("live.txt"), b"two").unwrap();
        fs::write(outside.join("live-target.txt"), b"keep me").unwrap();
        symlink(outside.join("nothing.txt"), dst.join("dangling.txt")).unwrap();
        symlink(outside.join("live-target.txt"), dst.join("live.txt")).unwrap();

        let (tx, mut rx) = unbounded();
        spawn_transfer_job(
            TransferKind::Copy,
            vec![src.join("dangling.txt"), src.join("live.txt")],
            dst.clone(),
            tx,
        );
        let mut prompts = 0;
        let mut status = None;
        while let Ok(Some(ev)) = wait_event(&mut rx) {
            match ev {
                TransferEvent::Conflict(mut prompt) => {
                    prompts += 1;
                    prompt.respond(ConflictDecision {
                        resolution: ConflictResolution::Overwrite,
                        apply_to_all: false,
                    });
                }
                TransferEvent::Finished { snapshot, .. } => {
                    status = Some(snapshot.status);
                    break;
                }
                TransferEvent::Progress(_) => {}
            }
        }
        let is_link = |p: PathBuf| fs::symlink_metadata(p).unwrap().file_type().is_symlink();
        let result = (
            prompts,
            status,
            is_link(dst.join("dangling.txt")),
            is_link(dst.join("live.txt")),
            fs::read(dst.join("live.txt")).unwrap(),
            fs::read(outside.join("live-target.txt")).unwrap(),
            outside.join("nothing.txt").exists(),
        );
        let _ = fs::remove_dir_all(&root);
        assert_eq!(
            result,
            (
                2,
                Some(TransferStatus::Completed),
                false,
                false,
                b"two".to_vec(),
                b"keep me".to_vec(),
                false
            )
        );
    }

    #[test]
    fn copying_a_folder_into_itself_through_a_link_is_refused_before_writing() {
        use std::os::unix::fs::symlink;
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_self_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("proj/sub")).unwrap();
        fs::write(root.join("proj/file.txt"), b"x").unwrap();
        symlink(root.join("proj"), root.join("alias")).unwrap();

        let (snapshot, _) = run_to_finish(
            TransferKind::Copy,
            vec![root.join("proj")],
            root.join("alias/sub"),
        );
        let left = fs::read_dir(root.join("proj/sub")).unwrap().count();
        let _ = fs::remove_dir_all(&root);
        let TransferStatus::Failed(err) = snapshot.status else {
            panic!("expected a failure, got {:?}", snapshot.status);
        };
        assert!(err.contains("into itself"), "{err}");
        assert_eq!(left, 0);
    }

    /// The report: a move into an existing folder deleted the source file the user chose to
    /// skip.
    #[test]
    fn a_move_merge_leaves_skipped_files_in_the_source() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_skip_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("folder")).unwrap();
        fs::create_dir_all(dst.join("folder")).unwrap();
        fs::write(src.join("folder/report.txt"), b"new report").unwrap();
        fs::write(src.join("folder/other.txt"), b"other").unwrap();
        fs::write(dst.join("folder/report.txt"), b"old report").unwrap();

        let (tx, mut rx) = unbounded();
        spawn_transfer_job(
            TransferKind::Move,
            vec![src.join("folder")],
            dst.clone(),
            tx,
        );
        let mut finished = None;
        while let Ok(Some(ev)) = wait_event(&mut rx) {
            match ev {
                TransferEvent::Conflict(mut prompt) => prompt.respond(ConflictDecision {
                    resolution: ConflictResolution::Skip,
                    apply_to_all: false,
                }),
                TransferEvent::Finished {
                    snapshot,
                    undo_action,
                    ..
                } => {
                    finished = Some((snapshot.status, undo_action));
                    break;
                }
                TransferEvent::Progress(_) => {}
            }
        }
        let contents = |p: PathBuf| fs::read(p).ok();
        let result = (
            contents(src.join("folder/report.txt")),
            contents(dst.join("folder/report.txt")),
            contents(dst.join("folder/other.txt")),
            src.join("folder/other.txt").exists(),
        );
        let _ = fs::remove_dir_all(&root);
        assert_eq!(
            finished,
            Some((
                TransferStatus::Completed,
                Some(UndoAction::Move {
                    pairs: vec![(src.join("folder/other.txt"), dst.join("folder/other.txt"))]
                })
            ))
        );
        assert_eq!(
            result,
            (
                Some(b"new report".to_vec()),
                Some(b"old report".to_vec()),
                Some(b"other".to_vec()),
                false
            )
        );
    }

    #[test]
    fn pause_holds_a_move_merge_part_way_and_cancel_ends_it() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_mpause_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("folder")).unwrap();
        fs::create_dir_all(dst.join("folder")).unwrap();
        for i in 0..20 {
            fs::write(src.join(format!("folder/{i}.txt")), b"x").unwrap();
        }
        // The first item the merge reaches clashes; Pause is pressed while it asks.
        let first = fs::read_dir(src.join("folder"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .file_name();
        fs::write(dst.join("folder").join(&first), b"old").unwrap();

        let (tx, mut rx) = unbounded();
        let (_, control) = spawn_transfer_job(
            TransferKind::Move,
            vec![src.join("folder")],
            dst.clone(),
            tx,
        );
        let mut left_while_paused = None;
        let mut status = None;
        while let Ok(Some(ev)) = wait_event(&mut rx) {
            match ev {
                TransferEvent::Conflict(mut prompt) => {
                    control.toggle_pause();
                    prompt.respond(ConflictDecision {
                        resolution: ConflictResolution::Skip,
                        apply_to_all: false,
                    });
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    left_while_paused = Some(fs::read_dir(src.join("folder")).unwrap().count());
                    control.cancel();
                }
                TransferEvent::Finished { snapshot, .. } => {
                    status = Some(snapshot.status);
                    break;
                }
                TransferEvent::Progress(_) => {}
            }
        }
        let _ = fs::remove_dir_all(&root);
        assert_eq!(left_while_paused, Some(20), "nothing moved while paused");
        assert_eq!(status, Some(TransferStatus::Cancelled));
    }

    #[test]
    fn a_missing_source_is_left_out_and_the_others_go_on() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_missing_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("here.txt"), b"x").unwrap();

        let (tx, mut rx) = unbounded();
        spawn_transfer_job(
            TransferKind::Copy,
            vec![src.join("gone.txt"), src.join("here.txt")],
            dst.clone(),
            tx,
        );
        let mut finished = None;
        while let Ok(Some(ev)) = wait_event(&mut rx) {
            if let TransferEvent::Finished {
                snapshot, left_out, ..
            } = ev
            {
                finished = Some((snapshot.status, left_out.missing));
                break;
            }
        }
        let copied = dst.join("here.txt").exists();
        let _ = fs::remove_dir_all(&root);
        assert_eq!(
            finished,
            Some((TransferStatus::Completed, vec![src.join("gone.txt")]))
        );
        assert!(copied);
    }

    #[test]
    fn a_copied_file_keeps_its_permission_bits() {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_mode_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("run.sh"), b"#!/bin/sh\n").unwrap();
        fs::set_permissions(src.join("run.sh"), fs::Permissions::from_mode(0o750)).unwrap();

        let (snapshot, _) =
            run_to_finish(TransferKind::Copy, vec![src.join("run.sh")], dst.clone());
        let mode = fs::metadata(dst.join("run.sh"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let leftovers: Vec<_> = fs::read_dir(&dst)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        let _ = fs::remove_dir_all(&root);
        assert_eq!(snapshot.status, TransferStatus::Completed);
        assert_eq!(mode, 0o750);
        assert_eq!(leftovers, ["run.sh"]);
    }

    #[test]
    fn a_finished_job_reports_all_of_its_work_done() {
        let root = std::env::temp_dir().join(format!(
            "file_manager_queue_progress_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("empty")).unwrap();
        fs::create_dir_all(&dst).unwrap();

        let (snapshot, _) = run_to_finish(TransferKind::Copy, vec![src.join("empty")], dst);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(snapshot.status, TransferStatus::Completed);
        assert_eq!(snapshot.files_done, snapshot.files_total);
        assert_eq!(snapshot.fraction(), 1.0);
    }

    #[test]
    fn a_cancelled_copy_can_still_undo_the_items_it_finished() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_cancel_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("a.txt"), b"a").unwrap();
        fs::write(src.join("b.txt"), b"b").unwrap();
        fs::write(dst.join("b.txt"), b"old b").unwrap();

        let (tx, mut rx) = unbounded();
        spawn_transfer_job(
            TransferKind::Copy,
            vec![src.join("a.txt"), src.join("b.txt")],
            dst.clone(),
            tx,
        );
        let mut finished = None;
        while let Ok(Some(ev)) = wait_event(&mut rx) {
            match ev {
                TransferEvent::Conflict(mut prompt) => prompt.respond(ConflictDecision {
                    resolution: ConflictResolution::Cancel,
                    apply_to_all: false,
                }),
                TransferEvent::Finished {
                    snapshot,
                    undo_action,
                    ..
                } => {
                    finished = Some((snapshot.status, undo_action));
                    break;
                }
                TransferEvent::Progress(_) => {}
            }
        }
        let _ = fs::remove_dir_all(&root);
        assert_eq!(
            finished,
            Some((
                TransferStatus::Cancelled,
                Some(UndoAction::Copy {
                    created: vec![dst.join("a.txt")]
                })
            ))
        );
    }

    /// The report: undoing a copy or move into an existing folder removed the files that were
    /// already in that folder.
    #[test]
    fn undo_after_merging_into_an_existing_folder_keeps_what_was_there() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_merge_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("folder/sub")).unwrap();
        fs::create_dir_all(dst.join("folder")).unwrap();
        fs::write(src.join("folder/new.txt"), b"new").unwrap();
        fs::write(src.join("folder/sub/deep.txt"), b"deep").unwrap();
        fs::write(dst.join("folder/old.txt"), b"old").unwrap();

        let (snapshot, copy_undo) =
            run_to_finish(TransferKind::Copy, vec![src.join("folder")], dst.clone());
        assert_eq!(snapshot.status, TransferStatus::Completed);
        let Some(UndoAction::Copy { mut created }) = copy_undo else {
            panic!("copy undo expected");
        };
        created.sort();
        assert_eq!(
            created,
            [dst.join("folder/new.txt"), dst.join("folder/sub")]
        );

        fs::remove_dir_all(&dst).unwrap();
        fs::create_dir_all(dst.join("folder")).unwrap();
        fs::write(dst.join("folder/old.txt"), b"old").unwrap();
        let (snapshot, move_undo) =
            run_to_finish(TransferKind::Move, vec![src.join("folder")], dst.clone());
        assert_eq!(snapshot.status, TransferStatus::Completed);
        let mut history = crate::undo::UndoHistory::default();
        history.push(move_undo.expect("move undo"));
        history.undo().unwrap();

        assert_eq!(fs::read(dst.join("folder/old.txt")).unwrap(), b"old");
        assert!(!dst.join("folder/new.txt").exists());
        assert_eq!(fs::read(src.join("folder/new.txt")).unwrap(), b"new");
        assert_eq!(fs::read(src.join("folder/sub/deep.txt")).unwrap(), b"deep");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn move_renames_into_place_and_records_undo_pairs() {
        let root =
            std::env::temp_dir().join(format!("file_manager_queue_move_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src_dir = root.join("src");
        let dst_dir = root.join("dst");
        fs::create_dir_all(src_dir.join("folder")).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();
        fs::write(src_dir.join("folder/inner.txt"), b"inner").unwrap();
        fs::write(src_dir.join("a.txt"), b"alpha").unwrap();

        let sources = vec![src_dir.join("a.txt"), src_dir.join("folder")];
        let (tx, mut rx) = unbounded();
        spawn_transfer_job(TransferKind::Move, sources.clone(), dst_dir.clone(), tx);

        let mut finished = None;
        while let Ok(Some(ev)) = wait_event(&mut rx) {
            if let TransferEvent::Finished {
                snapshot,
                undo_action,
                ..
            } = ev
            {
                finished = Some((snapshot, undo_action));
                break;
            }
        }
        let (snapshot, undo_action) = finished.expect("transfer finished");

        assert!(matches!(snapshot.status, TransferStatus::Completed));
        assert_eq!(snapshot.files_done, 2);
        assert!(!sources[0].exists() && !sources[1].exists());
        assert_eq!(fs::read(dst_dir.join("a.txt")).unwrap(), b"alpha");
        assert_eq!(
            fs::read(dst_dir.join("folder/inner.txt")).unwrap(),
            b"inner"
        );
        match undo_action {
            Some(UndoAction::Move { pairs }) => assert_eq!(
                pairs,
                vec![
                    (sources[0].clone(), dst_dir.join("a.txt")),
                    (sources[1].clone(), dst_dir.join("folder")),
                ]
            ),
            other => panic!("expected a Move undo action, got {other:?}"),
        }

        let _ = fs::remove_dir_all(&root);
    }

    fn wait_event(
        rx: &mut futures_channel::mpsc::UnboundedReceiver<TransferEvent>,
    ) -> Result<Option<TransferEvent>, ()> {
        for _ in 0..200 {
            if let Ok(ev) = rx.try_recv() {
                return Ok(Some(ev));
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        Err(())
    }
}
