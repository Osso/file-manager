//! File prompts, deletion, trash, and modal controls.

use super::*;

impl Workspace {
    pub fn open_luks_unlock_prompt(
        &mut self,
        vol: LockedLuksVolume,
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
        side: PaneSide,
        parent: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_text_prompt(
            "New Folder",
            "Create",
            "New folder",
            TextPromptKind::NewFolder { side, parent },
            window,
            cx,
        );
    }

    pub fn open_group_into_new_folder_prompt(
        &mut self,
        side: PaneSide,
        parent: PathBuf,
        sources: Vec<PathBuf>,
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
            TextPromptKind::GroupIntoNewFolder {
                side,
                parent,
                sources,
            },
            window,
            cx,
        );
    }

    pub fn open_new_file_prompt(
        &mut self,
        side: PaneSide,
        parent: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_text_prompt(
            "New File",
            "Create",
            "untitled.txt",
            TextPromptKind::NewFile { side, parent },
            window,
            cx,
        );
    }

    pub fn open_rename_prompt(
        &mut self,
        side: PaneSide,
        target: PathBuf,
        current_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_text_prompt(
            "Rename Item",
            "Rename",
            &current_name,
            TextPromptKind::Rename { side, target },
            window,
            cx,
        );
    }

    pub fn open_archive_password_prompt(
        &mut self,
        archive_path: PathBuf,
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
        input.update(cx, |s, cx| s.focus(window, cx));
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
        let Some(ActiveModal::TextPrompt { kind, input, .. }) = self.active_modal.clone() else {
            return;
        };
        let value = input.read(cx).value().to_string();
        match kind {
            TextPromptKind::ArchivePassword {
                archive_path,
                retry,
            } => {
                if value.is_empty() {
                    self.show_toast("Password cannot be empty.", ToastKind::Error, window, cx);
                    return;
                }
                set_archive_password(&archive_path, value);
                self.close_modal(cx);
                match retry {
                    ArchivePasswordRetry::BrowsePane(side) => {
                        self.refresh_pane(side, window, cx);
                    }
                    ArchivePasswordRetry::Extract {
                        archive_path,
                        inner_paths,
                        dest_dir,
                    } => {
                        self.extract_archive_entries_into(
                            archive_path,
                            inner_paths,
                            dest_dir,
                            window,
                            cx,
                        );
                    }
                    ArchivePasswordRetry::Preview => {
                        self.preview_location = None;
                        self.sync_preview_for_selection(cx);
                    }
                }
                self.focus_handle.focus(window, cx);
                return;
            }
            TextPromptKind::LuksUnlock { device, label } => {
                if value.is_empty() {
                    self.show_toast("Passphrase cannot be empty.", ToastKind::Error, window, cx);
                    return;
                }
                self.close_modal(cx);
                self.show_toast(
                    format!("Unlocking \"{label}\"..."),
                    ToastKind::Info,
                    window,
                    cx,
                );
                let tx = self.bg_tx.clone();
                let dev_for_ev = device.clone();
                tokio_runtime().spawn(async move {
                    let result =
                        tokio::task::spawn_blocking(move || unlock_and_mount_luks(&device, &value))
                            .await
                            .unwrap_or_else(|e| Err(format!("LUKS unlock task failed: {e}")));
                    let _ = tx.unbounded_send(BgEvent::LuksUnlockFinished {
                        device: dev_for_ev,
                        result,
                    });
                });
                self.focus_handle.focus(window, cx);
                return;
            }
            _ => {}
        }

        let kind_for_elev = kind.clone();
        let outcome = match kind {
            TextPromptKind::NewFolder { side, parent } => {
                file_manager_vfs::create_folder(&parent, &value)
                    .map(|p| (side, p.clone(), UndoAction::CreateDir { path: p }, None))
            }
            TextPromptKind::GroupIntoNewFolder {
                side,
                parent,
                sources,
            } => group_paths_into_new_folder(&parent, &value, &sources).map(|(folder, pairs)| {
                let count = pairs.len();
                let folder_name = folder
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| value.trim().to_string());
                (
                    side,
                    folder.clone(),
                    UndoAction::GroupIntoFolder { folder, pairs },
                    Some(format!("Moved {count} item(s) into \"{folder_name}\"")),
                )
            }),
            TextPromptKind::NewFile { side, parent } => {
                file_manager_vfs::create_file(&parent, &value)
                    .map(|p| (side, p.clone(), UndoAction::CreateFile { path: p }, None))
            }
            TextPromptKind::Rename { side, target } => {
                file_manager_vfs::rename_item(&target, &value).map(|new_p| {
                    (
                        side,
                        new_p.clone(),
                        UndoAction::Rename {
                            from: target,
                            to: new_p,
                        },
                        None,
                    )
                })
            }
            TextPromptKind::ArchivePassword { .. } | TextPromptKind::LuksUnlock { .. } => {
                unreachable!()
            }
        };

        match outcome {
            Ok((side, created_path, undo_action, success_toast)) => {
                self.undo_history.push(undo_action);
                let name = created_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned());
                if let Some(tab) = self.active_tab_mut() {
                    tab.model.pane_mut(side).pending_select_name = name;
                }
                self.close_modal(cx);
                self.refresh_pane(side, window, cx);
                if let Some(msg) = success_toast {
                    self.show_toast(msg, ToastKind::Success, window, cx);
                }
                self.focus_handle.focus(window, cx);
            }
            Err(err) => {
                if !is_elevated() && is_access_denied_message(&err) {
                    let trimmed = match file_manager_vfs::validate_entry_name(&value) {
                        Ok(t) => t.to_string(),
                        Err(v_err) => {
                            self.show_toast(v_err, ToastKind::Error, window, cx);
                            return;
                        }
                    };
                    let tx = self.bg_tx.clone();
                    match kind_for_elev {
                        TextPromptKind::NewFolder { side, parent } => {
                            self.close_modal(cx);
                            tokio_runtime().spawn(async move {
                                let res = tokio::task::spawn_blocking(move || {
                                    elevated_new_item(&parent, &trimmed, true)
                                        .map(|p| (p.clone(), UndoAction::CreateDir { path: p }))
                                        .map_err(|e| e.into_message())
                                })
                                .await
                                .unwrap_or_else(|e| {
                                    Err(format!("Elevated folder worker failed: {e}"))
                                });
                                let _ = tx.unbounded_send(BgEvent::ElevatedTextOpFinished {
                                    side,
                                    result: res,
                                });
                            });
                            return;
                        }
                        TextPromptKind::GroupIntoNewFolder {
                            side,
                            parent,
                            sources,
                        } => {
                            self.close_modal(cx);
                            tokio_runtime().spawn(async move {
                                let res = tokio::task::spawn_blocking(move || {
                                    let folder = elevated_new_item(&parent, &trimmed, true)
                                        .map_err(|e| e.into_message())?;
                                    let mut pairs = Vec::with_capacity(sources.len());
                                    for src in &sources {
                                        if let Some(file_name) = src.file_name() {
                                            let dest = folder.join(file_name);
                                            if src != &folder && src != &dest {
                                                pairs.push((src.clone(), dest));
                                            }
                                        }
                                    }
                                    if !pairs.is_empty() {
                                        file_manager_platform::elevated_transfer_paths(
                                            true, &pairs,
                                        )
                                        .map_err(|e| e.into_message())?;
                                    }
                                    Ok((
                                        folder.clone(),
                                        UndoAction::GroupIntoFolder { folder, pairs },
                                    ))
                                })
                                .await
                                .unwrap_or_else(|e| {
                                    Err(format!("Elevated folder grouping worker failed: {e}"))
                                });
                                let _ = tx.unbounded_send(BgEvent::ElevatedTextOpFinished {
                                    side,
                                    result: res,
                                });
                            });
                            return;
                        }
                        TextPromptKind::NewFile { side, parent } => {
                            self.close_modal(cx);
                            tokio_runtime().spawn(async move {
                                let res = tokio::task::spawn_blocking(move || {
                                    elevated_new_item(&parent, &trimmed, false)
                                        .map(|p| (p.clone(), UndoAction::CreateFile { path: p }))
                                        .map_err(|e| e.into_message())
                                })
                                .await
                                .unwrap_or_else(|e| {
                                    Err(format!("Elevated file worker failed: {e}"))
                                });
                                let _ = tx.unbounded_send(BgEvent::ElevatedTextOpFinished {
                                    side,
                                    result: res,
                                });
                            });
                            return;
                        }
                        TextPromptKind::Rename { side, target } => {
                            self.close_modal(cx);
                            tokio_runtime().spawn(async move {
                                let res = tokio::task::spawn_blocking(move || {
                                    elevated_rename_item(&target, &trimmed)
                                        .map(|new_p| {
                                            (
                                                new_p.clone(),
                                                UndoAction::Rename {
                                                    from: target,
                                                    to: new_p,
                                                },
                                            )
                                        })
                                        .map_err(|e| e.into_message())
                                })
                                .await
                                .unwrap_or_else(|e| {
                                    Err(format!("Elevated rename worker failed: {e}"))
                                });
                                let _ = tx.unbounded_send(BgEvent::ElevatedTextOpFinished {
                                    side,
                                    result: res,
                                });
                            });
                            return;
                        }
                        TextPromptKind::ArchivePassword { .. }
                        | TextPromptKind::LuksUnlock { .. } => {}
                    }
                }
                self.show_toast(err, ToastKind::Error, window, cx);
            }
        }
    }

    pub fn trash_selected(
        &mut self,
        side: PaneSide,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let paths = self.selected_local_paths(side);
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        let tx = self.bg_tx.clone();
        // Run COM IFileOperation (Recycle Bin) off the GPUI UI thread to prevent Win32 message re-entrancy.
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                move_to_trash(&paths).map(|()| {
                    let msg = if count == 1 {
                        "Moved item to Recycle Bin".to_string()
                    } else {
                        format!("Moved {count} items to Recycle Bin")
                    };
                    Some(msg)
                })
            })
            .await
            .unwrap_or_else(|e| Err(format!("Recycle Bin worker failed: {e}")));
            let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                result,
                refresh_side: Some(side),
            });
        });
    }

    pub fn prompt_permanent_delete(&mut self, side: PaneSide, cx: &mut Context<Self>) {
        let paths = self.selected_local_paths(side);
        if paths.is_empty() {
            return;
        }
        self.active_modal = Some(ActiveModal::ConfirmPermanentDelete { side, paths });
        cx.notify();
    }

    pub fn confirm_permanent_delete(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(ActiveModal::ConfirmPermanentDelete { side, paths }) = self.active_modal.take()
        else {
            return;
        };
        cx.notify();
        let total = paths.len();
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                delete_permanently_batch(&paths)
                    .map(|()| Some(format!("Permanently deleted {total} item(s)")))
            })
            .await
            .unwrap_or_else(|e| Err(format!("Delete worker failed: {e}")));
            let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                result,
                refresh_side: Some(side),
            });
        });
    }

    pub fn close_modal(&mut self, cx: &mut Context<Self>) {
        if self.backdrop_slider_dragging {
            self.backdrop_slider_dragging = false;
            let _ = self.settings.save();
            self.broadcast_appearance_sync(cx);
        }
        self.active_modal = None;
        self.modal_subs.clear();
        cx.notify();
    }

    pub fn refresh_trash_items(&mut self, cx: &mut Context<Self>) {
        self.trash_loading = true;
        self.trash_error = None;
        let tx = self.bg_tx.clone();
        std::thread::Builder::new()
            .name("file-manager-trash-list".to_string())
            .spawn(move || {
                let res = list_trash_items();
                let _ = tx.unbounded_send(BgEvent::TrashLoaded(res));
            })
            .ok();
        cx.notify();
    }

    pub fn restore_trash_item(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        let tx = self.bg_tx.clone();
        std::thread::Builder::new()
            .name("file-manager-trash-restore".to_string())
            .spawn(move || {
                let result = restore_trash_items(&[id]).map(|_| format!("Restored \"{name}\""));
                let _ = tx.unbounded_send(BgEvent::TrashActionDone { result });
            })
            .ok();
        cx.notify();
    }

    pub fn restore_all_trash_action(&mut self, cx: &mut Context<Self>) {
        let tx = self.bg_tx.clone();
        std::thread::Builder::new()
            .name("file-manager-trash-restore-all".to_string())
            .spawn(move || {
                let result =
                    restore_all_trash_items().map(|n| format!("Restored {n} item(s) from Trash"));
                let _ = tx.unbounded_send(BgEvent::TrashActionDone { result });
            })
            .ok();
        cx.notify();
    }

    pub fn purge_trash_item(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        let tx = self.bg_tx.clone();
        std::thread::Builder::new()
            .name("file-manager-trash-purge".to_string())
            .spawn(move || {
                let result =
                    purge_trash_items(&[id]).map(|_| format!("Permanently deleted \"{name}\""));
                let _ = tx.unbounded_send(BgEvent::TrashActionDone { result });
            })
            .ok();
        cx.notify();
    }

    pub fn empty_trash_action(&mut self, cx: &mut Context<Self>) {
        let tx = self.bg_tx.clone();
        std::thread::Builder::new()
            .name("file-manager-trash-empty".to_string())
            .spawn(move || {
                let result = empty_trash().map(|n| format!("Emptied Trash ({n} item(s) deleted)"));
                let _ = tx.unbounded_send(BgEvent::TrashActionDone { result });
            })
            .ok();
        cx.notify();
    }
}

/// Creates a new folder named `folder_name` inside `parent` and atomically moves every item in
/// `sources` into it. Rolls back already-moved items and removes the empty folder if any rename
/// fails so partial/broken states are never left behind.
pub(super) fn group_paths_into_new_folder(
    parent: &Path,
    folder_name: &str,
    sources: &[PathBuf],
) -> Result<(PathBuf, Vec<(PathBuf, PathBuf)>), String> {
    if sources.is_empty() {
        return Err("No items selected to group.".to_string());
    }
    let folder = file_manager_vfs::create_folder(parent, folder_name)?;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(sources.len());

    for src in sources {
        if src == &folder || !src.exists() {
            continue;
        }
        let Some(file_name) = src.file_name() else {
            continue;
        };
        let dest = folder.join(file_name);
        if let Err(err) = std::fs::rename(src, &dest) {
            // Roll back any items already moved so the operation stays clean on failure.
            for (orig, placed) in moved.iter().rev() {
                let _ = std::fs::rename(placed, orig);
            }
            let _ = std::fs::remove_dir(&folder);
            return Err(format!(
                "Failed moving \"{}\" into \"{}\": {err}",
                file_name.to_string_lossy(),
                folder
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ));
        }
        moved.push((src.clone(), dest));
    }

    if moved.is_empty() {
        let _ = std::fs::remove_dir(&folder);
        return Err("No selected items could be moved into the new folder.".to_string());
    }

    Ok((folder, moved))
}
