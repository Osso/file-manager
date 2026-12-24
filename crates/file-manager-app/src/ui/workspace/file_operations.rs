//! File prompts, deletion, trash, and modal controls.

use super::*;
use file_manager_core::count_noun;

impl Workspace {
    /// Mounts `drive` and opens it in the active tab; a locked one asks for its passphrase first.
    pub fn mount_drive(
        &mut self,
        drive: UnmountedVolume,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if drive.locked {
            return self.open_luks_unlock_prompt(drive, window, cx);
        }
        self.show_toast(
            format!("Mounting \"{}\"...", drive.display_title()),
            ToastKind::Info,
            cx,
        );
        self.spawn_mount(move || mount_volume(&drive.device));
    }

    /// Runs `mount` in the background; the mountpoint it returns opens in the tab active now.
    fn spawn_mount(&self, mount: impl FnOnce() -> Result<PathBuf, String> + Send + 'static) {
        let tx = self.bg_tx.clone();
        let tab_id = self.active_tab().map(|t| t.model.id);
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(mount)
                .await
                .unwrap_or_else(|e| Err(format!("Mount task failed: {e}")));
            let _ = tx.unbounded_send(BgEvent::Drive(DriveEvent::MountFinished { tab_id, result }));
        });
    }

    fn open_luks_unlock_prompt(
        &mut self,
        vol: UnmountedVolume,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = vol.display_title();
        self.open_text_prompt(
            "Unlock Encrypted Volume",
            "Unlock & Mount",
            "",
            TextPromptKind::LuksUnlock {
                device: vol.device,
                label,
            },
            window,
            cx,
        );
    }

    pub fn open_new_folder_prompt(
        &mut self,
        parent: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_text_prompt(
            "New Folder",
            "Create",
            "New folder",
            TextPromptKind::NewFolder { parent },
            window,
            cx,
        );
    }

    pub fn open_group_into_new_folder_prompt(
        &mut self,
        parent: PathBuf,
        sources: Rc<[PathBuf]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if sources.is_empty() {
            return;
        }
        self.open_text_prompt(
            "New Folder with Selection",
            "Create & Move",
            "New folder",
            TextPromptKind::GroupIntoNewFolder { parent, sources },
            window,
            cx,
        );
    }

    pub fn open_new_file_prompt(
        &mut self,
        parent: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_text_prompt(
            "New File",
            "Create",
            "untitled.txt",
            TextPromptKind::NewFile { parent },
            window,
            cx,
        );
    }

    pub fn open_rename_prompt(
        &mut self,
        target: PathBuf,
        current_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_text_prompt(
            "Rename Item",
            "Rename",
            &current_name,
            TextPromptKind::Rename { target },
            window,
            cx,
        );
    }

    pub fn open_archive_password_prompt(
        &mut self,
        archive_path: PathBuf,
        message: String,
        retry: ArchivePasswordRetry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_text_prompt(
            "Archive Password",
            "Unlock",
            "",
            TextPromptKind::ArchivePassword {
                archive_path,
                message,
                retry,
            },
            window,
            cx,
        );
    }

    fn open_text_prompt(
        &mut self,
        title: &'static str,
        confirm_label: &'static str,
        initial: &str,
        kind: TextPromptKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial_owned = initial.to_string();
        let masked = kind.is_masked();
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            if masked {
                state = state.masked(true);
            }
            state.set_value(initial_owned, window, cx);
            state
        });
        let selection = prompt_name_selection(&kind, initial);
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.set_selected_range(selection, cx);
        });
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.submit_text_prompt(window, cx);
            }
        });
        self.modal_subs = vec![sub];
        self.active_modal = Some(ActiveModal::TextPrompt {
            title,
            confirm_label,
            kind,
            input,
        });
        cx.notify();
    }

    pub fn submit_text_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ActiveModal::TextPrompt { kind, input, .. }) = &self.active_modal else {
            return;
        };
        let value = input.read(cx).value().to_string();
        let outcome = match kind {
            TextPromptKind::ArchivePassword { .. } => {
                return self.submit_archive_password(value, window, cx);
            }
            TextPromptKind::LuksUnlock { device, label } => {
                return self.submit_luks_unlock(device.clone(), label.clone(), value, window, cx);
            }
            TextPromptKind::NewFolder { parent } => file_manager_vfs::create_folder(parent, &value)
                .map(|p| Some((p.clone(), UndoAction::CreateDir { path: p }, None))),
            TextPromptKind::GroupIntoNewFolder { parent, sources } => {
                group_into_new_folder_outcome(parent, &value, sources)
            }
            TextPromptKind::NewFile { parent } => file_manager_vfs::create_file(parent, &value)
                .map(|p| Some((p.clone(), UndoAction::CreateFile { path: p }, None))),
            // An unchanged name renames nothing.
            TextPromptKind::Rename { target } => rename_outcome(target, &value),
        };
        if outcome.is_err() && kind.subject_is_gone() {
            // Another name cannot help: the prompt closes and the error says what failed.
            self.close_modal(cx);
            self.focus_handle.focus(window, cx);
        }
        self.finish_text_prompt(outcome, window, cx);
    }

    /// Closes the prompt after its action: the item it made or renamed is selected once the
    /// folder reloads, and the action can be undone. `Ok(None)` (nothing changed) leaves the
    /// selection as it was; an error keeps the prompt open (unless its item is gone, see
    /// `submit_text_prompt`).
    fn finish_text_prompt(
        &mut self,
        outcome: Result<PromptDone, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let done = match outcome {
            Ok(done) => done,
            Err(err) => return self.show_toast(err, ToastKind::Error, cx),
        };
        self.close_modal(cx);
        self.focus_handle.focus(window, cx);
        let Some((path, undo_action, success_toast)) = done else {
            return;
        };
        // A pin follows the item this prompt renamed or grouped into a new folder.
        match &undo_action {
            UndoAction::Rename { from, to } => {
                self.follow_pins_after_moves(&[(from.clone(), to.clone())], cx)
            }
            UndoAction::GroupIntoFolder { pairs, .. } => self.follow_pins_after_moves(pairs, cx),
            _ => {}
        }
        self.undo_history.push(undo_action);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // An item the view leaves out cannot be selected: say why it is not there.
        let unlisted = self.active_tab_mut().and_then(|tab| {
            let pane = &mut tab.model.pane;
            pane.pending_selection = [Location::local(&path)].into();
            pane.unlisted_reason(&name)
        });
        self.refresh_pane(cx);
        if let Some(reason) = unlisted {
            self.show_toast(
                format!("\"{name}\" is not shown: {reason}"),
                ToastKind::Info,
                cx,
            );
        } else if let Some(msg) = success_toast {
            self.show_toast(msg, ToastKind::Success, cx);
        }
    }

    fn submit_archive_password(
        &mut self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if value.is_empty() {
            self.show_toast("Password cannot be empty.", ToastKind::Error, cx);
            return;
        }
        // Move the original selection back to the worker only after accepting the input.
        let Some(ActiveModal::TextPrompt {
            kind:
                TextPromptKind::ArchivePassword {
                    archive_path,
                    retry,
                    ..
                },
            ..
        }) = self.active_modal.take()
        else {
            unreachable!("only an archive password prompt submits an archive password");
        };
        set_archive_password(&archive_path, value);
        self.close_modal(cx);
        match retry {
            ArchivePasswordRetry::BrowsePane => {
                self.refresh_pane(cx);
            }
            ArchivePasswordRetry::Extract {
                inner_paths,
                dest_dir,
            } => {
                self.extract_archive_entries_into(archive_path, inner_paths, dest_dir, cx);
            }
            ArchivePasswordRetry::Preview => {
                self.preview_location = None;
                self.sync_preview_for_selection(cx);
            }
        }
        self.focus_handle.focus(window, cx);
    }

    fn submit_luks_unlock(
        &mut self,
        device: String,
        label: String,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if value.is_empty() {
            self.show_toast("Passphrase cannot be empty.", ToastKind::Error, cx);
            return;
        }
        self.close_modal(cx);
        self.show_toast(format!("Unlocking \"{label}\"..."), ToastKind::Info, cx);
        self.spawn_mount(move || unlock_and_mount_luks(&device, &value));
        self.focus_handle.focus(window, cx);
    }

    pub fn trash_selected(&mut self, cx: &mut Context<Self>) {
        let paths = self.selected_local_paths_for("Move to Trash", cx);
        self.trash_paths(paths, cx);
    }

    /// Moves `paths` to the Trash, undoable like Delete/Move to Trash, with the same
    /// toast and errors whatever handed them over (the selection, or a sidebar drop).
    pub fn trash_paths(&mut self, paths: Vec<PathBuf>, cx: &App) {
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        let tx = self.bg_tx.clone();
        let undo_key = crate::shortcuts::hint("undo", cx);
        tokio_runtime().spawn(async move {
            let (undo, result) = tokio::task::spawn_blocking(move || {
                let (undo, result) = file_manager_ops::trash_with_undo(&paths);
                let (moved, restored) = match count {
                    1 => ("Moved item to Trash".to_string(), "it"),
                    _ => (format!("Moved {count} items to Trash"), "them"),
                };
                let message = match undo_key {
                    Some(key) => format!("{moved} ({key} restores {restored})"),
                    None => moved,
                };
                (undo, result.map(|()| message))
            })
            .await
            .unwrap_or_else(|e| (None, Err(format!("Trash worker failed: {e}"))));
            let _ = tx.unbounded_send(BgEvent::TrashFinished { undo, result });
        });
    }

    pub fn prompt_permanent_delete(&mut self, cx: &mut Context<Self>) {
        let paths = self.selected_local_paths_for("Delete", cx);
        if paths.is_empty() {
            return;
        }
        self.active_modal = Some(ActiveModal::ConfirmPermanentDelete { paths });
        cx.notify();
    }

    pub fn confirm_permanent_delete(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::ConfirmPermanentDelete { paths }) = self.active_modal.take() else {
            return;
        };
        cx.notify();
        let total = paths.len();
        let pins = self.settings.pinned_folders.clone();
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let (deleted, result) =
                tokio::task::spawn_blocking(move || delete_with_pins(&paths, &pins))
                    .await
                    .unwrap_or_else(|e| (Vec::new(), Err(format!("Delete worker failed: {e}"))));
            let result =
                result.map(|()| format!("Permanently deleted {}", count_noun(total, "item")));
            let _ = tx.unbounded_send(BgEvent::PermanentDeleteFinished { result, deleted });
        });
    }

    pub fn close_modal(&mut self, cx: &mut Context<Self>) {
        self.active_modal = None;
        self.modal_subs.clear();
        cx.notify();
    }

    /// Dismissing the quit question keeps the interrupted prompt's input and subscriptions.
    pub(crate) fn dismiss_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shows_quit_transfers_prompt() {
            self.close_modal(cx);
            return;
        }
        self.active_modal = self.active_modal.take().and_then(ActiveModal::dismiss_quit);
        self.resume_interrupted_input(window, cx);
        cx.notify();
    }

    /// After a failure the old rows only serve to restore selection by ID on
    /// recovery. Do not expose them to the view or keyboard during a retry.
    pub(crate) fn listed_trash_items(&self) -> &[TrashEntry] {
        if self.trash_error.is_some() {
            return &[];
        }
        &self.trash_items
    }

    pub fn refresh_trash_items(&mut self, cx: &mut Context<Self>) {
        self.trash_loading = true;
        self.trash_generation = self.trash_generation.wrapping_add(1);
        let generation = self.trash_generation;
        let tx = self.bg_tx.clone();
        std::thread::Builder::new()
            .name("file-manager-trash-list".to_string())
            .spawn(move || {
                let result = list_trash_items();
                let _ =
                    tx.unbounded_send(BgEvent::Trash(TrashEvent::Loaded { generation, result }));
            })
            .expect("failed to spawn file-manager-trash-list thread");
        cx.notify();
    }

    /// Runs one Trash job on its own thread; its message or error arrives as `TrashActionDone`.
    fn spawn_trash_action(
        &self,
        thread: &str,
        job: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        let tx = self.bg_tx.clone();
        std::thread::Builder::new()
            .name(format!("file-manager-trash-{thread}"))
            .spawn(move || {
                let _ = tx.unbounded_send(BgEvent::Trash(TrashEvent::ActionDone { result: job() }));
            })
            .expect("failed to spawn a Trash thread");
    }

    /// Restores trashed `items` (id, name).
    pub fn restore_trash_entries(&self, items: Vec<(OsString, String)>) {
        let done = trash_done_message("Restored", &items);
        let ids: Vec<OsString> = items.into_iter().map(|(id, _)| id).collect();
        self.spawn_trash_action("restore", move || restore_trash_items(&ids).map(|_| done));
    }

    pub fn restore_all_trash_action(&self) {
        self.spawn_trash_action("restore-all", || {
            restore_all_trash_items()
                .map(|n| format!("Restored {} from Trash", count_noun(n, "item")))
        });
    }

    /// Deletes trashed `items` (id, name) permanently.
    pub fn purge_trash_entries(&self, items: Vec<(OsString, String)>) {
        if items.is_empty() {
            return;
        }
        let done = trash_done_message("Permanently deleted", &items);
        let ids: Vec<OsString> = items.into_iter().map(|(id, _)| id).collect();
        self.spawn_trash_action("purge", move || purge_trash_items(&ids).map(|_| done));
    }

    /// A click on Trash row `row`: selects it; Ctrl toggles it, Shift extends to it, as in the
    /// file list.
    pub fn click_trash_row(
        &mut self,
        row: usize,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = &mut self.trash_selection;
        let (shift, control) = (ev.modifiers.shift, ev.modifiers.control);
        // The file list keeps a multi-selection until mouse-up for a drag; Trash rows do not
        // drag.
        if super::selection::apply_entry_left_mouse_down_selection(selection, row, shift, control) {
            selection.select_only(row);
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// The selected Trash items (id, name), in list order.
    pub(super) fn selected_trash_entries(&self) -> Vec<(OsString, String)> {
        let listed = self.listed_trash_items();
        self.trash_selection
            .selected
            .iter()
            .filter_map(|&row| listed.get(row))
            .map(|item| (item.id.clone(), item.name.clone()))
            .collect()
    }

    /// Enter in the Trash: restores the selected items.
    pub fn restore_selected_trash_items(&mut self) {
        let items = self.selected_trash_entries();
        if !items.is_empty() {
            self.restore_trash_entries(items);
        }
    }

    pub fn empty_trash_action(&mut self, cx: &mut Context<Self>) {
        if self.trash_emptying.is_some() {
            return;
        }
        self.trash_emptying = Some(EmptyTrashProgress { done: 0, total: 0 });
        let tx = self.bg_tx.clone();
        std::thread::Builder::new()
            .name("file-manager-trash-empty".to_string())
            .spawn(move || {
                let mut last_sent = std::time::Instant::now();
                let result = empty_trash(|progress| {
                    if last_sent.elapsed() >= std::time::Duration::from_millis(50) {
                        last_sent = std::time::Instant::now();
                        let _ =
                            tx.unbounded_send(BgEvent::Trash(TrashEvent::EmptyProgress(progress)));
                    }
                })
                .map(|n| format!("Emptied Trash ({} deleted)", count_noun(n, "item")));
                let _ = tx.unbounded_send(BgEvent::Trash(TrashEvent::EmptyDone { result }));
            })
            .expect("failed to spawn file-manager-trash-empty thread");
        cx.notify();
    }
}

/// The part of a prompt's initial name selected for overtyping: a file's stem (so typing keeps
/// `.txt`), or a folder's whole name. Dotfiles like `.bashrc` have no extension to keep.
fn prompt_name_selection(kind: &TextPromptKind, name: &str) -> std::ops::Range<usize> {
    let keeps_extension = match kind {
        TextPromptKind::NewFile { .. } => true,
        TextPromptKind::Rename { target } => !target.is_dir(),
        _ => false,
    };
    let end = match name.rfind('.') {
        Some(dot) if keeps_extension && dot > 0 => dot,
        _ => name.len(),
    };
    0..end
}

/// Creates a new folder named `folder_name` inside `parent` and atomically moves every item in
/// `sources` into it. If a source is gone, two share a name, or any move fails, nothing stays
/// moved and the new folder is removed.
pub(super) fn group_paths_into_new_folder(
    parent: &Path,
    folder_name: &str,
    sources: &[PathBuf],
) -> Result<(PathBuf, Vec<(PathBuf, PathBuf)>), String> {
    if sources.is_empty() {
        return Err("No items selected to group.".to_string());
    }
    let folder = file_manager_vfs::create_folder(parent, folder_name)?;
    let pairs: Vec<(PathBuf, PathBuf)> = sources
        .iter()
        .filter(|src| **src != folder)
        .filter_map(|src| Some((src.clone(), folder.join(src.file_name()?))))
        .collect();
    let moved = if pairs.is_empty() {
        Err("No selected items could be moved into the new folder.".to_string())
    } else {
        file_manager_ops::rename_pairs_two_phase(&pairs)
    };
    if let Err(err) = moved {
        // Empty again after the rollback; a restore failure is already named in `err`.
        return Err(match std::fs::remove_dir(&folder) {
            Ok(()) => err,
            Err(rm) => format!("{err} (cannot remove {}: {rm})", folder.display()),
        });
    }
    Ok((folder, pairs))
}

/// Keep only removals that can affect pins. A large tree need not store every deleted path.
pub(super) fn delete_with_pins(
    paths: &[PathBuf],
    pins: &[PathBuf],
) -> (Vec<PathBuf>, Result<(), String>) {
    let mut tracked: HashSet<&Path> = pins.iter().flat_map(|pin| pin.ancestors()).collect();
    let mut deleted = Vec::new();
    let result = delete_permanently_batch(paths, |path| {
        if tracked.remove(path) {
            deleted.push(path.to_owned());
        }
    });
    (deleted, result)
}

/// "Restored \"a.txt\"" for one item, "Restored 3 items" for more.
fn trash_done_message(verb: &str, items: &[(OsString, String)]) -> String {
    match items {
        [(_, name)] => format!("{verb} \"{name}\""),
        _ => format!(
            "{verb} {}",
            file_manager_core::count_noun(items.len(), "item")
        ),
    }
}

/// What a text prompt did: the item it made or renamed, its undo, and an optional success
/// toast. `None`: nothing changed.
type PromptDone = Option<(PathBuf, UndoAction, Option<String>)>;

fn rename_outcome(target: &Path, value: &str) -> Result<PromptDone, String> {
    let path = file_manager_vfs::rename_item(target, value)?;
    Ok((path != target).then(|| {
        let undo = UndoAction::Rename {
            from: target.to_owned(),
            to: path.clone(),
        };
        (path, undo, None)
    }))
}

/// Groups `sources` into a new folder `name` in `parent`.
fn group_into_new_folder_outcome(
    parent: &Path,
    name: &str,
    sources: &[PathBuf],
) -> Result<PromptDone, String> {
    let (folder, pairs) = group_paths_into_new_folder(parent, name, sources)?;
    let count = pairs.len();
    let folder_name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.trim().to_string());
    Ok(Some((
        folder.clone(),
        UndoAction::GroupIntoFolder { folder, pairs },
        Some(format!(
            "Moved {} into \"{folder_name}\"",
            count_noun(count, "item")
        )),
    )))
}

#[cfg(test)]
mod prompt_selection_tests {
    use super::*;

    #[test]
    fn files_select_the_stem_and_folders_the_whole_name() {
        let dir = std::env::temp_dir();
        let new_file = TextPromptKind::NewFile {
            parent: dir.clone(),
        };
        assert_eq!(prompt_name_selection(&new_file, "untitled.txt"), 0..8);
        assert_eq!(prompt_name_selection(&new_file, "archive.tar.gz"), 0..11);
        assert_eq!(prompt_name_selection(&new_file, ".bashrc"), 0..7);
        assert_eq!(prompt_name_selection(&new_file, "Makefile"), 0..8);

        let new_folder = TextPromptKind::NewFolder {
            parent: dir.clone(),
        };
        assert_eq!(prompt_name_selection(&new_folder, "New folder"), 0..10);

        let rename_dir = TextPromptKind::Rename {
            target: dir.clone(),
        };
        assert_eq!(prompt_name_selection(&rename_dir, "v1.2"), 0..4);
        let rename_file = TextPromptKind::Rename {
            target: dir.join("fm-no-such-file.jpg"),
        };
        assert_eq!(prompt_name_selection(&rename_file, "photo.jpg"), 0..5);
    }
}
