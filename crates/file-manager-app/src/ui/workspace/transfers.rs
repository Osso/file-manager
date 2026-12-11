//! Clipboard, transfer operations, conflicts, and undo history.

use super::*;
use crate::theme::count_noun;

impl Workspace {
    pub fn is_path_cut(&self, path: &Path) -> bool {
        self.cut_paths.contains(path)
    }

    pub fn copy_or_cut_selected(&mut self, is_cut: bool, cx: &mut Context<Self>) {
        let paths = self.selected_local_paths_for(if is_cut { "Cut" } else { "Copy" }, cx);
        if paths.is_empty() {
            return;
        }
        match set_clipboard_files(&paths, is_cut) {
            Ok(()) => {
                self.cut_paths.clear();
                if is_cut {
                    self.cut_paths.extend(paths.iter().cloned());
                }
                let verb = if is_cut { "Cut" } else { "Copied" };
                let msg = format!("{verb} {} to clipboard", count_noun(paths.len(), "item"));
                self.show_toast(msg, ToastKind::Success, cx);
            }
            Err(err) => self.show_toast(err, ToastKind::Error, cx),
        }
    }

    pub fn paste_clipboard_into(&mut self, dest_dir: PathBuf, cx: &mut Context<Self>) {
        match get_clipboard_files() {
            Ok(Some(clip)) => {
                let kind = if clip.is_cut {
                    TransferKind::Move
                } else {
                    TransferKind::Copy
                };
                let effective =
                    filter_effective_transfer_sources(kind, clip.paths, &dest_dir, false);
                if effective.is_empty() {
                    // Cut files pasted where they already are: nothing moves, and they stay cut.
                    // Copied paths are only left out when they have no name: the root folder.
                    let why = if clip.is_cut {
                        "The cut items are already here."
                    } else {
                        "Nothing to paste: the clipboard names only the root folder."
                    };
                    self.show_toast(why, ToastKind::Info, cx);
                    return;
                }
                if clip.is_cut {
                    // Cut files are pasted once, as in Nautilus: a second paste finds nothing.
                    self.cut_paths.clear();
                    cx.notify();
                    if let Err(err) = clear_clipboard() {
                        self.show_toast(err, ToastKind::Error, cx);
                    }
                }
                self.enqueue_transfer(kind, effective, dest_dir, cx);
            }
            Ok(None) => {
                self.show_toast("Clipboard does not contain files.", ToastKind::Info, cx);
            }
            Err(err) => self.show_toast(err, ToastKind::Error, cx),
        }
    }

    pub fn handle_dropped_paths(
        &mut self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        force_copy: bool,
        cx: &mut Context<Self>,
    ) {
        if sources.is_empty() {
            return;
        }
        if !dest_dir.is_dir() {
            let message = format!(
                "Nothing was moved or copied: \"{}\" is no longer a folder.",
                dest_dir.display()
            );
            return self.show_toast(message, ToastKind::Error, cx);
        }
        let groups = if force_copy {
            vec![(TransferKind::Copy, sources)]
        } else {
            match split_by_drop_kind(sources, &dest_dir) {
                Ok(groups) => groups,
                Err((src, err)) => {
                    self.show_toast(
                        format!("Cannot read \"{}\": {err}", src.display()),
                        ToastKind::Error,
                        cx,
                    );
                    return;
                }
            }
        };
        for (kind, sources) in groups {
            let effective = filter_effective_transfer_sources(kind, sources, &dest_dir, true);
            if !effective.is_empty() {
                self.enqueue_transfer(kind, effective, dest_dir.clone(), cx);
            }
        }
    }

    fn enqueue_transfer(
        &mut self,
        kind: TransferKind,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let sources = filter_effective_transfer_sources(kind, sources, &dest_dir, false);
        if sources.is_empty() {
            return;
        }
        let (xfer_tx, mut xfer_rx) = unbounded::<TransferEvent>();
        let (snapshot, control) = spawn_transfer_job(kind, sources.clone(), dest_dir, xfer_tx);
        self.transfers.push(TransferJobState {
            snapshot,
            control,
            sources,
        });

        let bg_tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            while let Some(ev) = xfer_rx.next().await {
                if bg_tx.unbounded_send(BgEvent::Transfer(ev)).is_err() {
                    break;
                }
            }
        });
        cx.notify();
    }

    pub fn toggle_pause_transfer(&mut self, job_id: Uuid, cx: &mut Context<Self>) {
        if let Some(job) = self.transfers.iter().find(|j| j.snapshot.job_id == job_id)
            && job.snapshot.kind.pausable()
        {
            job.control.toggle_pause();
            cx.notify();
        }
    }

    pub fn cancel_transfer(&mut self, job_id: Uuid, cx: &mut Context<Self>) {
        self.cancel_extraction_job(job_id);
        if let Some(job) = self.transfers.iter().find(|j| j.snapshot.job_id == job_id) {
            job.control.cancel();
            cx.notify();
        }
    }

    /// Sets an extraction row's cancel flag (its `TransferControl` is a dummy: extraction
    /// carries its own flag, which the extraction thread polls).
    fn cancel_extraction_job(&self, job_id: Uuid) {
        if let Some(cancel) = self.extraction_cancels.get(&job_id) {
            cancel.store(true, Ordering::Release);
        }
    }

    pub fn dismiss_transfer(&mut self, job_id: Uuid, cx: &mut Context<Self>) {
        self.drop_transfers(|j| j.snapshot.job_id != job_id, cx);
    }

    fn active_transfers(&self) -> impl Iterator<Item = &TransferJobState> {
        self.transfers
            .iter()
            .filter(|j| !j.snapshot.status.is_terminal())
    }

    /// Pauses every running transfer, or resumes them all when all are already paused.
    pub fn toggle_pause_all_transfers(&mut self, cx: &mut Context<Self>) {
        let pause = self
            .active_transfers()
            .filter(|j| j.snapshot.kind.pausable())
            .any(|j| !j.control.is_paused());
        for job in self.active_transfers() {
            if job.control.is_paused() != pause {
                job.control.toggle_pause();
            }
        }
        cx.notify();
    }

    pub fn cancel_all_transfers(&mut self, cx: &mut Context<Self>) {
        for job in self.active_transfers() {
            job.control.cancel();
            self.cancel_extraction_job(job.snapshot.job_id);
        }
        cx.notify();
    }

    /// The Transfers drawer row under the keyboard cursor; `None` when the drawer does not
    /// have the keys, or another overlay opened over it (Settings, say) and has them.
    pub fn transfer_cursor(&self) -> Option<usize> {
        self.transfer_cursor.filter(|_| !self.overlay_open())
    }

    /// Ctrl+J: gives the keys to the Transfers drawer (its first job), or gives them back.
    /// Nothing changes while another overlay has the keys.
    pub(super) fn toggle_transfer_cursor(&mut self, cx: &mut Context<Self>) {
        if self.overlay_open() {
            return;
        }
        self.transfer_cursor = match self.transfer_cursor {
            Some(_) => None,
            None => (!self.transfers.is_empty()).then_some(0),
        };
        cx.notify();
    }

    /// Removes the jobs `keep` rejects; the drawer cursor stays on its row (the last one when
    /// that row left), and gives the keys back when no job is left.
    pub(super) fn drop_transfers(
        &mut self,
        keep: impl Fn(&TransferJobState) -> bool,
        cx: &mut Context<Self>,
    ) {
        let before = self.transfers.len();
        self.transfers.retain(|job| keep(job));
        if self.transfers.len() == before {
            return;
        }
        let last = self.transfers.len().checked_sub(1);
        self.transfer_cursor = self
            .transfer_cursor
            .and_then(|row| last.map(|last| row.min(last)));
        cx.notify();
    }

    /// Escape: the drawer gives the keys back.
    pub(super) fn leave_transfer_cursor(&mut self, cx: &mut Context<Self>) {
        self.transfer_cursor = None;
        cx.notify();
    }

    /// Transfers drawer keys: ↑ / ↓ / Home / End move the cursor; P or Space pauses or resumes
    /// the job under it; Delete or C cancels it, or clears it once finished.
    pub(super) fn handle_transfer_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(row) = self.transfer_cursor() else {
            return;
        };
        let Some(job) = self.transfers.get(row) else {
            return;
        };
        if ev.keystroke.modifiers.modified() {
            return;
        }
        let job_id = job.snapshot.job_id;
        let finished = job.snapshot.status.is_terminal();
        match ev.keystroke.key.as_str() {
            key @ ("up" | "down" | "home" | "end") => {
                if let Some(next) = crate::ui::stepped_row(Some(row), self.transfers.len(), key) {
                    self.transfer_cursor = Some(next);
                    cx.notify();
                }
            }
            // A held key repeats: the job would flicker between paused and running.
            _ if ev.is_held => {}
            "p" | "space" if !finished => self.toggle_pause_transfer(job_id, cx),
            "delete" | "c" if finished => self.dismiss_transfer(job_id, cx),
            "delete" | "c" => self.cancel_transfer(job_id, cx),
            _ => {}
        }
    }

    pub fn clear_finished_transfers(&mut self, cx: &mut Context<Self>) {
        self.drop_transfers(|j| !j.snapshot.status.is_terminal(), cx);
    }

    /// Conflict dialog keys: O overwrite, S skip, K keep both, A toggle "apply to all".
    /// Escape cancels through `CancelOrDismiss`; Enter is deliberately unbound so no single
    /// stray key overwrites a file. A held key does not repeat: it would answer the next
    /// prompts before they are seen. The prompt takes the focus when it appears, so keys in the
    /// first moment after are ignored: they were typed for a field (the `o` of "photo" would
    /// overwrite), as browsers delay the buttons of a security prompt.
    pub(super) fn handle_conflict_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        const UNSEEN: std::time::Duration = std::time::Duration::from_millis(500);
        let mods = ev.keystroke.modifiers;
        if ev.is_held
            || self.conflict_shown_at.elapsed() < UNSEEN
            || mods.control
            || mods.alt
            || mods.platform
        {
            return;
        }
        let resolution = match ev.keystroke.key.as_str() {
            "o" => ConflictResolution::Overwrite,
            "s" => ConflictResolution::Skip,
            "k" => ConflictResolution::KeepBoth,
            "a" => return self.toggle_conflict_apply_all(cx),
            _ => return,
        };
        self.resolve_active_conflict(resolution, cx);
    }

    pub fn toggle_conflict_apply_all(&mut self, cx: &mut Context<Self>) {
        self.conflict_apply_to_all = !self.conflict_apply_to_all;
        cx.notify();
    }

    pub fn resolve_active_conflict(
        &mut self,
        resolution: ConflictResolution,
        cx: &mut Context<Self>,
    ) {
        if let Some(mut prompt) = self.conflict_queue.pop_front() {
            prompt.respond(ConflictDecision {
                resolution,
                apply_to_all: self.conflict_apply_to_all,
            });
            self.conflict_apply_to_all = false;
            // The next job's prompt appears now: keys meant for this one do not answer it.
            if !self.conflict_queue.is_empty() {
                self.conflict_shown_at = Instant::now();
            }
            cx.notify();
        }
    }

    pub fn undo_last_action(&mut self, cx: &mut Context<Self>) {
        match self.undo_history.undo() {
            Ok(msg) => {
                // The folders it touched are not known here: every size is counted again.
                self.folder_size_cache.clear();
                self.refresh_all_panes(cx);
                self.show_toast(msg, ToastKind::Info, cx);
            }
            Err(err) => self.show_toast(err, ToastKind::Error, cx),
        }
    }

    pub fn redo_last_action(&mut self, cx: &mut Context<Self>) {
        match self.undo_history.redo() {
            Ok(msg) => {
                self.folder_size_cache.clear();
                self.refresh_all_panes(cx);
                self.show_toast(msg, ToastKind::Info, cx);
            }
            Err(err) => self.show_toast(err, ToastKind::Error, cx),
        }
    }

    pub fn copy_text_to_clipboard(&mut self, text: &str, notice: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        self.show_toast(notice, ToastKind::Success, cx);
    }

    /// Copies one or more local paths as plain text, one per line.
    pub fn copy_paths_to_clipboard(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let joined = match path_lines(paths) {
            Ok(joined) => joined,
            Err(err) => return self.show_toast(err, ToastKind::Error, cx),
        };
        let notice = if paths.len() > 1 {
            format!("{} paths copied", paths.len())
        } else {
            "Path copied".to_string()
        };
        self.copy_text_to_clipboard(&joined, &notice, cx);
    }

    pub fn create_link_beside(&mut self, target: PathBuf, hardlink: bool, cx: &mut Context<Self>) {
        let Some(parent) = target.parent() else {
            return;
        };
        let suffix = if hardlink { "hardlink" } else { "symlink" };
        let dest = unique_keep_both_path(&parent.join(link_name_beside(&target, suffix)));
        match make_link(&target, &dest, hardlink) {
            Ok(()) => {
                let kind_label = if hardlink { "Hardlink" } else { "Symlink" };
                self.show_toast(
                    format!(
                        "Created {kind_label} \"{}\"",
                        dest.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    ToastKind::Info,
                    cx,
                );
                self.finish_created_links(parent, vec![dest], cx);
            }
            Err(err) => {
                self.show_toast(err, ToastKind::Error, cx);
            }
        }
    }

    /// Makes the links created in `dir` undoable (Ctrl+Z moves them to the Trash) and selects
    /// them when the active pane shows `dir`.
    fn finish_created_links(&mut self, dir: &Path, created: Vec<PathBuf>, cx: &mut Context<Self>) {
        if created.is_empty() {
            return;
        }
        if let Some(tab) = self.active_tab_mut()
            && tab.model.pane.location.as_local_path() == Some(dir)
        {
            tab.model.pane.pending_select_names = created
                .iter()
                .filter_map(|link| link.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .collect();
        }
        self.undo_history.push(UndoAction::CreateLinks { created });
        self.refresh_pane(cx);
    }

    pub fn paste_clipboard_as_links(
        &mut self,
        dest_dir: PathBuf,
        hardlink: bool,
        cx: &mut Context<Self>,
    ) {
        let clip = match get_clipboard_files() {
            Ok(Some(clip)) => clip,
            Ok(None) => {
                self.show_toast("Clipboard does not contain files.", ToastKind::Info, cx);
                return;
            }
            Err(err) => {
                self.show_toast(err, ToastKind::Error, cx);
                return;
            }
        };
        let total = clip.paths.len();
        let (created, failures) = link_into(clip.paths, &dest_dir, hardlink);
        let created_count = created.len();
        let label = if hardlink { "hardlink" } else { "symlink" };
        self.finish_created_links(&dest_dir, created, cx);
        match failures.first() {
            None => {
                let msg = format!("Created {}", count_noun(created_count, label));
                self.show_toast(msg, ToastKind::Info, cx);
            }
            Some(first) => {
                let msg =
                    format!("Created {created_count} of {total} {label}s. First error: {first}");
                self.show_toast(msg, ToastKind::Error, cx);
            }
        }
    }
}

/// "photo - symlink.jpg" for `target` photo.jpg and `suffix` "symlink" (a folder keeps no
/// extension).
fn link_name_beside(target: &Path, suffix: &str) -> String {
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("link");
    match target.extension().and_then(|e| e.to_str()) {
        Some(ext) if !target.is_dir() => format!("{stem} - {suffix}.{ext}"),
        _ => format!("{stem} - {suffix}"),
    }
}

fn make_link(target: &Path, dest: &Path, hardlink: bool) -> Result<(), String> {
    if hardlink {
        create_hardlink(target, dest)
    } else {
        create_symlink(target, dest)
    }
}

/// Links each of `sources` into `dest_dir` under its own name (a free one when it is taken).
/// Returns the links made and the errors.
fn link_into(
    sources: Vec<PathBuf>,
    dest_dir: &Path,
    hardlink: bool,
) -> (Vec<PathBuf>, Vec<String>) {
    let mut created = Vec::new();
    let mut failures = Vec::new();
    for src in sources {
        let Some(name) = src.file_name() else {
            failures.push(format!("\"{}\" has no file name", src.display()));
            continue;
        };
        let dest = unique_keep_both_path(&dest_dir.join(name));
        match make_link(&src, &dest, hardlink) {
            Ok(()) => created.push(dest),
            Err(err) => failures.push(err),
        }
    }
    (created, failures)
}

/// Sources that one drop moves, or copies.
pub(super) type DropGroup = (TransferKind, Vec<PathBuf>);

/// What dropping `sources` into `dest_dir` does, item by item: a move within one filesystem, a
/// copy onto another (a USB stick, another partition), like Nautilus. Returns the non-empty
/// groups, or the first source that cannot be read.
pub(super) fn split_by_drop_kind(
    sources: Vec<PathBuf>,
    dest_dir: &Path,
) -> Result<Vec<DropGroup>, (PathBuf, std::io::Error)> {
    use std::os::unix::fs::MetadataExt;
    let dest_dev = dest_dir
        .metadata()
        .map_err(|err| (dest_dir.to_path_buf(), err))?
        .dev();
    let (mut moves, mut copies) = (Vec::new(), Vec::new());
    for src in sources {
        match src.symlink_metadata() {
            Ok(meta) if meta.dev() == dest_dev => moves.push(src),
            Ok(_) => copies.push(src),
            Err(err) => return Err((src, err)),
        }
    }
    Ok([(TransferKind::Move, moves), (TransferKind::Copy, copies)]
        .into_iter()
        .filter(|(_, group)| !group.is_empty())
        .collect())
}

pub(super) fn filter_effective_transfer_sources(
    kind: TransferKind,
    sources: Vec<PathBuf>,
    dest_dir: &Path,
    ignore_self_nesting: bool,
) -> Vec<PathBuf> {
    sources
        .into_iter()
        .filter(|src| {
            let Some(name) = src.file_name() else {
                return false;
            };
            if kind == TransferKind::Move && *src == dest_dir.join(name) {
                return false;
            }
            if ignore_self_nesting && dest_dir.starts_with(src) {
                return false;
            }
            true
        })
        .collect()
}

/// Returns `true` when dropping `sources` into `dest_dir` via internal drag-and-drop
/// would actually move or copy at least one item.
pub fn is_valid_internal_drop_target(sources: &[PathBuf], dest_dir: &Path) -> bool {
    // An unreadable source or target gets no highlight; dropping it reports the error.
    let Ok(groups) = split_by_drop_kind(sources.to_vec(), dest_dir) else {
        return false;
    };
    groups.into_iter().any(|(kind, group)| {
        !filter_effective_transfer_sources(kind, group, dest_dir, true).is_empty()
    })
}

/// How many of `jobs` have not reached a terminal status (queued, running, paused, or
/// waiting on a conflict): the count the quit question names.
pub(super) fn count_running(jobs: &[TransferJobState]) -> usize {
    jobs.iter()
        .filter(|job| !job.snapshot.status.is_terminal())
        .count()
}

/// `paths` as plain text, one per line: the Copy Path clipboard text. A path that is not UTF-8
/// (clipboard text is) or holds a line break (it would read as two paths) cannot be copied
/// as it is: the error names it, and nothing is copied.
pub(super) fn path_lines(paths: &[PathBuf]) -> Result<String, String> {
    let lines = paths
        .iter()
        .map(|path| match path.to_str() {
            Some(text) if !text.contains('\n') => Ok(text),
            Some(_) => Err(format!(
                "Path not copied: \"{}\" holds a line break",
                path.display()
            )),
            None => Err(format!(
                "Path not copied: \"{}\" is not UTF-8 text",
                path.display()
            )),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(lines.join("\n"))
}

/// Results of background work.
impl Workspace {
    pub(super) fn apply_transfer_event(
        &mut self,
        xfer_ev: TransferEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match xfer_ev {
            TransferEvent::Progress(snap) => {
                if let Some(job) = self
                    .transfers
                    .iter_mut()
                    .find(|j| j.snapshot.job_id == snap.job_id)
                {
                    job.snapshot = snap;
                    cx.notify();
                }
            }
            TransferEvent::Conflict(prompt) => {
                self.conflict_apply_to_all = false;
                if self.conflict_queue.is_empty() {
                    self.conflict_shown_at = Instant::now();
                }
                self.conflict_queue.push_back(prompt);
                // Its O / S / K / A keys go to the workspace, wherever focus was (a filter or
                // address field) when the question came.
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
            TransferEvent::Finished {
                snapshot,
                undo_action,
                left_out,
            } => self.finish_transfer(snapshot, undo_action, &left_out, window, cx),
        }
    }

    fn finish_transfer(
        &mut self,
        snapshot: TransferSnapshot,
        undo_action: Option<UndoAction>,
        left_out: &LeftOut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let job_id = snapshot.job_id;
        let target_dir = snapshot.target_dir.clone();
        let status = snapshot.status.clone();
        let kind = snapshot.kind;
        let auto_dismiss = matches!(
            status,
            TransferStatus::Completed | TransferStatus::Cancelled
        );
        let mut job_sources: Vec<PathBuf> = Vec::new();
        if let Some(job) = self
            .transfers
            .iter_mut()
            .find(|j| j.snapshot.job_id == job_id)
        {
            job.snapshot = snapshot;
            job_sources = job.sources.clone();
        }
        if let Some(undo) = undo_action {
            self.undo_history.push(undo);
        }
        if kind == TransferKind::Move {
            // Only what actually moved stops being drawn as cut (the system clipboard was emptied
            // at paste); an unrelated drag-and-drop move leaves the cut marks alone.
            self.cut_paths
                .retain(|path| path.symlink_metadata().is_ok());
        }
        for dir in &dirs_touched_by_transfer(&target_dir, &job_sources) {
            self.refresh_panes_showing(dir, cx);
        }
        self.toast_transfer_outcome(status, left_out, cx);
        if auto_dismiss {
            self.dismiss_transfer_later(job_id, window, cx);
        }
        self.proceed_with_quit(window, cx);
        cx.notify();
    }

    /// One toast shows at a time: a failure also names what was left out before it.
    fn toast_transfer_outcome(
        &mut self,
        status: TransferStatus,
        left_out: &LeftOut,
        cx: &mut Context<Self>,
    ) {
        let left_out_note = left_out_messages(left_out).join(". ");
        if let TransferStatus::Failed(err) = status {
            let message = if left_out_note.is_empty() {
                err
            } else {
                format!("{err}. {left_out_note}")
            };
            self.show_toast(message, ToastKind::Error, cx);
        } else if !left_out_note.is_empty() {
            self.show_toast(left_out_note, ToastKind::Info, cx);
        }
    }

    /// Removes the finished job `job_id` from the transfers panel after 3 s.
    pub(super) fn dismiss_transfer_later(
        &mut self,
        job_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |weak, cx| {
            smol_sleep(Duration::from_secs(3)).await;
            let _ = weak.update_in(cx, |this, _window, cx| {
                this.drop_transfers(|j| j.snapshot.job_id != job_id, cx);
            });
        })
        .detach();
    }
}

/// Names what a transfer left where it was (at most three items of each kind by name).
fn left_out_messages(left_out: &LeftOut) -> Vec<String> {
    let named = |paths: &[PathBuf]| {
        const NAMED: usize = 3;
        let mut names: Vec<String> = paths
            .iter()
            .take(NAMED)
            .map(|path| format!("\"{}\"", path.display()))
            .collect();
        if paths.len() > NAMED {
            names.push(format!("and {} more", paths.len() - NAMED));
        }
        names.join(", ")
    };
    let mut messages = Vec::new();
    if !left_out.special.is_empty() {
        messages.push(format!(
            "Left out {} (sockets, FIFOs and devices are not copied): {}",
            crate::theme::count_noun(left_out.special.len(), "special file"),
            named(&left_out.special)
        ));
    }
    if !left_out.type_clashes.is_empty() {
        messages.push(format!(
            "Not replaced, because a folder and a file have the same name: {}",
            named(&left_out.type_clashes)
        ));
    }
    if !left_out.missing.is_empty() {
        messages.push(format!(
            "Not found (moved or deleted since they were chosen): {}",
            named(&left_out.missing)
        ));
    }
    messages
}

/// The folders a transfer changed: the target, its parent, and each source's parent, each once.
fn dirs_touched_by_transfer(target_dir: &Path, sources: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = vec![target_dir.to_path_buf()];
    if let Some(parent) = target_dir.parent() {
        dirs.push(parent.to_path_buf());
    }
    for src in sources {
        if let Some(src_parent) = src.parent()
            && !dirs.iter().any(|d| d == src_parent)
        {
            dirs.push(src_parent.to_path_buf());
        }
    }
    dirs
}
