//! Clipboard, transfer operations, conflicts, and undo history.

use super::*;
use file_manager_core::count_noun;

/// The items cut to the clipboard, drawn dimmed. One set for every window: a paste or a new
/// copy in any window ends the marks in all of them.
#[derive(Default)]
struct CutMarks(HashSet<PathBuf>);

impl Global for CutMarks {}

pub(crate) fn is_path_cut(path: &Path, cx: &App) -> bool {
    cx.try_global::<CutMarks>()
        .is_some_and(|marks| marks.0.contains(path))
}

/// Changes the cut marks and redraws every window, since each draws them.
fn update_cut_marks(cx: &mut App, change: impl FnOnce(&mut HashSet<PathBuf>)) {
    change(&mut cx.default_global::<CutMarks>().0);
    cx.refresh_windows();
}

impl Workspace {
    pub fn copy_or_cut_selected(&mut self, is_cut: bool, cx: &mut Context<Self>) {
        let paths = self.selected_local_paths_for(if is_cut { "Cut" } else { "Copy" }, cx);
        if paths.is_empty() {
            return;
        }
        match set_clipboard_files(&paths, is_cut) {
            Ok(()) => {
                update_cut_marks(cx, |marks| {
                    marks.clear();
                    if is_cut {
                        marks.extend(paths.iter().cloned());
                    }
                });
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
                    filter_effective_transfer_sources(kind, &clip.paths, &dest_dir, false);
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
                    update_cut_marks(cx, HashSet::clear);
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

    /// Drops `sources` into `dest_dir` as `kind` transfers: internal drags pass the kind
    /// `drop_kind` picks from Ctrl at the drop, files from other apps always copy.
    pub fn handle_dropped_paths(
        &mut self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        kind: TransferKind,
        cx: &mut Context<Self>,
    ) {
        if sources.is_empty() {
            return;
        }
        if let Err(message) = file_manager_ops::queue::check_transfer_destination(&dest_dir) {
            return self.show_toast(message, ToastKind::Error, cx);
        }
        let effective = filter_effective_transfer_sources(kind, &sources, &dest_dir, true);
        if !effective.is_empty() {
            self.enqueue_transfer(kind, effective, dest_dir, cx);
        }
    }

    fn enqueue_transfer(
        &mut self,
        kind: TransferKind,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let sources = filter_effective_transfer_sources(kind, &sources, &dest_dir, false);
        if sources.is_empty() {
            return;
        }
        let (xfer_tx, mut xfer_rx) = unbounded::<TransferEvent>();
        let selection_at_start = self
            .active_tab()
            .filter(|tab| tab.model.pane.location.as_local_path() == Some(dest_dir.as_path()))
            .map(|tab| (tab.model.id, selected_names(&tab.model.pane)));
        let (snapshot, control) = spawn_transfer_job(kind, sources.clone(), dest_dir, xfer_tx);
        self.transfers.push(TransferJobState {
            snapshot,
            control,
            sources,
            archive_path: None,
            selection_at_start,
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
        self.cancel_archive_job(job_id);
        if let Some(job) = self.transfers.iter().find(|j| j.snapshot.job_id == job_id) {
            job.control.cancel();
            cx.notify();
        }
    }

    /// Sets an archive row's cancel flag (its `TransferControl` is a dummy: an archive
    /// job carries its own flag, which its thread polls).
    fn cancel_archive_job(&self, job_id: Uuid) {
        if let Some(cancel) = self.archive_job_cancels.get(&job_id) {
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
            self.cancel_archive_job(job.snapshot.job_id);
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
    pub(super) fn handle_conflict_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        self.resolve_active_conflict(resolution, window, cx);
    }

    pub fn toggle_conflict_apply_all(&mut self, cx: &mut Context<Self>) {
        self.conflict_apply_to_all = !self.conflict_apply_to_all;
        cx.notify();
    }

    pub fn resolve_active_conflict(
        &mut self,
        resolution: ConflictResolution,
        window: &mut Window,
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
            } else {
                self.resume_address_edit(window, cx);
            }
            cx.notify();
        }
    }

    /// An address the prompt interrupted (see `subscribe_address_input`) takes the keys back,
    /// as typed (user-approved 2026-12-11).
    fn resume_address_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab()
            && tab.ui.editing_address
        {
            let input = tab.ui.address_input.clone();
            input.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    pub fn undo_last_action(&mut self, cx: &mut Context<Self>) {
        // What undo will do, so a pin can follow it back once it succeeds.
        let action = self.undo_history.peek_undo().cloned();
        let result = self.undo_history.undo();
        if result.is_ok()
            && let Some(action) = &action
        {
            self.follow_pins_after_undo(action, cx);
        }
        // Restore can return some items before reporting the missing ones.
        let restore = matches!(action, Some(UndoAction::Trash { .. }));
        self.show_history_step(result, restore, cx);
    }

    pub fn redo_last_action(&mut self, cx: &mut Context<Self>) {
        let (action, result) = self.undo_history.redo_with_action();
        let action = action.cloned();
        if let Some(action) = &action {
            self.follow_pins_after_redo(action, cx);
        }
        self.show_history_step(result, action.is_some(), cx);
    }

    /// After a successful undo: pins follow the moves back. A pin removed when its folder was
    /// trashed is not brought back (undo of Trash restores the folder, not the pin).
    fn follow_pins_after_undo(&mut self, action: &UndoAction, cx: &mut Context<Self>) {
        let back = |pairs: &[(PathBuf, PathBuf)]| -> Vec<(PathBuf, PathBuf)> {
            pairs
                .iter()
                .map(|(old, new)| (new.clone(), old.clone()))
                .collect()
        };
        match action {
            UndoAction::Rename { from, to } => {
                self.follow_pins_after_moves(&[(to.clone(), from.clone())], cx)
            }
            UndoAction::BulkRename { pairs }
            | UndoAction::Move { pairs, .. }
            | UndoAction::GroupIntoFolder { pairs, .. } => {
                self.follow_pins_after_moves(&back(pairs), cx)
            }
            _ => {}
        }
    }

    /// Follow the moves or deletions the redo completed, including a partial Delete.
    fn follow_pins_after_redo(&mut self, action: &UndoAction, cx: &mut Context<Self>) {
        match action {
            UndoAction::Trash { items } => {
                self.forget_pins_after_deletes(items.iter().map(|item| &item.path), cx)
            }
            UndoAction::Rename { from, to } => {
                self.follow_pins_after_moves(&[(from.clone(), to.clone())], cx)
            }
            UndoAction::BulkRename { pairs }
            | UndoAction::Move { pairs, .. }
            | UndoAction::GroupIntoFolder { pairs, .. } => self.follow_pins_after_moves(pairs, cx),
            _ => {}
        }
    }

    fn show_history_step(
        &mut self,
        result: Result<String, String>,
        may_have_changed_on_error: bool,
        cx: &mut Context<Self>,
    ) {
        if result.is_ok() || may_have_changed_on_error {
            self.folder_size_cache.clear();
            self.refresh_all_panes(cx);
        }
        self.show_result_toast(result, ToastKind::Info, cx);
    }
}

/// What an internal drag-and-drop does: a move, or a copy while Ctrl is held at the drop.
/// The filesystem of the target never changes this (the 2026-12-09 st_dev rule is gone):
/// a move across filesystems is a copy plus a delete in the transfer worker.
pub fn drop_kind(control_held: bool) -> TransferKind {
    if control_held {
        TransferKind::Copy
    } else {
        TransferKind::Move
    }
}

pub(super) fn filter_effective_transfer_sources(
    kind: TransferKind,
    sources: &[PathBuf],
    dest_dir: &Path,
    ignore_self_nesting: bool,
) -> Vec<PathBuf> {
    sources
        .iter()
        .filter(|src| {
            let Some(name) = src.file_name() else {
                return false;
            };
            if kind == TransferKind::Move && **src == dest_dir.join(name) {
                return false;
            }
            if ignore_self_nesting && dest_dir.starts_with(src) {
                return false;
            }
            true
        })
        .cloned()
        .collect()
}

/// Returns `true` when dropping `sources` into `dest_dir` via internal drag-and-drop,
/// with Ctrl held or not as `control_held` says, would move or copy at least one item.
pub fn is_valid_internal_drop_target(
    sources: &[PathBuf],
    dest_dir: &Path,
    control_held: bool,
) -> bool {
    !filter_effective_transfer_sources(drop_kind(control_held), sources, dest_dir, true).is_empty()
}

/// The items a drop on the sidebar Trash row actually trashes: the ones with a name.
/// A path like `/` has no file name and cannot be trashed. Ctrl at the drop changes
/// nothing here: a Trash drop always trashes (it never copies), so unlike
/// [`drop_kind`] this decision takes no modifier.
pub fn trash_drop_sources(sources: &[PathBuf]) -> Vec<PathBuf> {
    sources
        .iter()
        .filter(|src| src.file_name().is_some())
        .cloned()
        .collect()
}

/// Returns `true` when a drop on the sidebar Trash row would trash at least one item.
pub fn is_valid_trash_drop_target(sources: &[PathBuf]) -> bool {
    !trash_drop_sources(sources).is_empty()
}

/// The names selected in `pane`. A transfer only applies to the same local folder, so
/// file names are an exact before-snapshot there (selection itself is by `Location`).
fn selected_names(pane: &PaneModel) -> BTreeSet<OsString> {
    pane.selected_entries()
        .into_iter()
        .filter_map(|entry| entry.location.as_local_path()?.file_name())
        .map(ToOwned::to_owned)
        .collect()
}

/// The locations of the items `undo` made directly in `dir`, from their original
/// destination paths: what a finished paste or drop selects there.
pub(super) fn locations_made_in(undo: &UndoAction, dir: &Path) -> HashSet<Location> {
    let made: Vec<&PathBuf> = match undo {
        UndoAction::Copy { created, .. } => created.iter().map(|item| &item.path).collect(),
        UndoAction::Move { pairs, .. } => pairs.iter().map(|(_, to)| to).collect(),
        _ => Vec::new(),
    };
    made.into_iter()
        .filter(|path| path.parent() == Some(dir))
        .map(Location::local)
        .collect()
}

/// How many of `jobs` have not reached a terminal status (queued, running, paused, or
/// waiting on a conflict): the count the quit question names.
pub(super) fn count_running(jobs: &[TransferJobState]) -> usize {
    jobs.iter()
        .filter(|job| !job.snapshot.status.is_terminal())
        .count()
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
        let auto_dismiss = matches!(status, TransferStatus::Cancelled)
            || (status == TransferStatus::Completed && snapshot.permissions_not_kept.is_empty());
        let permissions_note = snapshot.permissions_not_kept_summary();
        let (job_sources, selection_at_start) = self.store_final_snapshot(snapshot);
        if let Some(undo) = undo_action {
            self.record_transfer_undo(undo, selection_at_start, &target_dir, cx);
        }
        if kind == TransferKind::Move {
            // Only what actually moved stops being drawn as cut (the system clipboard was emptied
            // at paste); an unrelated drag-and-drop move leaves the cut marks alone.
            update_cut_marks(cx, |marks| {
                marks.retain(|path| path.symlink_metadata().is_ok())
            });
        }
        for dir in &dirs_touched_by_transfer(&target_dir, &job_sources) {
            self.refresh_panes_showing(dir, cx);
        }
        self.relist_drives();
        self.proceed_with_unmount(window, cx);
        self.toast_transfer_outcome(status, left_out, &permissions_note, cx);
        if auto_dismiss {
            self.dismiss_transfer_later(job_id, window, cx);
        }
        self.proceed_with_quit(window, cx);
        cx.notify();
    }

    /// Records a finished transfer's `undo`: a Move (cut/paste, drag move) carries pins to
    /// where the items went, and what it made in `target_dir` is selected when the tab it
    /// started from still has the selection it had then.
    fn record_transfer_undo(
        &mut self,
        undo: UndoAction,
        selection_at_start: Option<(Uuid, BTreeSet<OsString>)>,
        target_dir: &Path,
        cx: &mut Context<Self>,
    ) {
        if let UndoAction::Move { pairs, .. } = &undo {
            self.follow_pins_after_moves(pairs, cx);
        }
        if let Some((tab_id, before)) = selection_at_start {
            let made = locations_made_in(&undo, target_dir);
            self.select_after_reload(tab_id, target_dir, &before, made);
        }
        self.undo_history.push(undo);
    }

    /// Keeps the job's last `snapshot` for its drawer row; returns its sources and the
    /// selection it started with (empty for a job no longer listed).
    fn store_final_snapshot(
        &mut self,
        snapshot: TransferSnapshot,
    ) -> (Vec<PathBuf>, Option<(Uuid, BTreeSet<OsString>)>) {
        let job_id = snapshot.job_id;
        let Some(job) = self
            .transfers
            .iter_mut()
            .find(|j| j.snapshot.job_id == job_id)
        else {
            return (Vec::new(), None);
        };
        job.snapshot = snapshot;
        (job.sources.clone(), job.selection_at_start.take())
    }

    /// Selects `made` in tab `tab_id` once it reloads, if it still shows `dir` with the names
    /// `before` selected (user-approved 2026-12-11): a selection the user changed while the
    /// job ran stays.
    fn select_after_reload(
        &mut self,
        tab_id: Uuid,
        dir: &Path,
        before: &BTreeSet<OsString>,
        made: HashSet<Location>,
    ) {
        if made.is_empty() {
            return;
        }
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.model.id == tab_id)
            && tab.model.pane.location.as_local_path() == Some(dir)
            && selected_names(&tab.model.pane) == *before
        {
            tab.model.pane.pending_selection = made;
        }
    }

    /// One toast shows at a time: a failure also names what was left out before it.
    fn toast_transfer_outcome(
        &mut self,
        status: TransferStatus,
        left_out: &LeftOut,
        permissions_note: &Option<String>,
        cx: &mut Context<Self>,
    ) {
        let mut notes = left_out_messages(left_out);
        if let Some(note) = permissions_note {
            notes.push(note.clone());
        }
        let left_out_note = notes.join(". ");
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
            file_manager_core::count_noun(left_out.special.len(), "special file"),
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
