//! Context menus, shell commands, and custom scripts.

use super::*;

/// Where "Open in New Tab" goes for `entry`: a folder, or an archive browsed as a folder.
pub(crate) fn new_tab_target(entry: &FileEntry) -> Option<Location> {
    if entry.is_dir() {
        return Some(entry.location.clone());
    }
    let path = entry.location.as_local_path()?;
    is_supported_archive(path).then(|| Location::archive(path, ""))
}

/// The path Copy Path copies for an item: its own path, or for an item inside an archive the
/// archive's path joined with the inner one. Kept as bytes, so a name that is not UTF-8 is
/// refused by the copy, not changed.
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

fn copied_path(location: &Location) -> Option<PathBuf> {
    match location {
        Location::Local(path) => Some(path.clone()),
        Location::Archive {
            archive_path,
            inner_path,
        } => Some(archive_path.join(inner_path)),
        _ => None,
    }
}

impl Workspace {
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

    /// Copies the selected items' paths, one per line (palette "Copy Path of Selection").
    pub fn copy_selected_paths(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = self
            .active_tab()
            .map(|t| t.model.pane.selected_entries())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|e| copied_path(&e.location))
            .collect();
        if paths.is_empty() {
            self.show_toast("Nothing selected", ToastKind::Info, cx);
        } else {
            self.copy_paths_to_clipboard(&paths, cx);
        }
    }

    /// Opens the selected folder or archive in a new tab.
    pub fn open_selected_in_new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self
            .active_tab()
            .and_then(|t| t.model.pane.primary_selected_entry())
            .and_then(new_tab_target);
        match target {
            Some(location) => self.open_new_tab(location, window, cx),
            None => self.show_toast("Select a folder or archive first", ToastKind::Info, cx),
        }
    }

    /// Pins the selected folder to the sidebar's Favorites.
    pub fn pin_selected_folder(&mut self, cx: &mut Context<Self>) {
        let folder = self
            .active_tab()
            .and_then(|t| t.model.pane.primary_selected_entry())
            .filter(|e| e.is_dir())
            .and_then(|e| e.location.as_local_path().map(Path::to_path_buf));
        match folder {
            Some(path) => self.pin_folder(path, cx),
            None => self.show_toast("Select a folder first", ToastKind::Info, cx),
        }
    }

    pub fn handle_entry_right_click(
        &mut self,
        vis_idx: usize,
        ev: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.pending_collapse_selection = None;
        self.entry_double_click.reset();
        let entry_opt = {
            let Some(tab) = self.active_tab_mut() else {
                return;
            };
            let pane = &mut tab.model.pane;
            if !pane.selection.contains(vis_idx) {
                pane.selection.select_only(vis_idx);
                pane.recompute_selection_bytes();
            }
            pane.visible_entry(vis_idx).cloned()
        };

        self.sync_preview_for_selection(cx);

        if let Some(entry) = entry_opt {
            self.open_context_menu(ev.position, ContextMenuTarget::Entry { entry }, cx);
        }
    }

    pub fn open_pane_bg_context_menu(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let loc_opt = self.active_tab().map(|t| t.model.pane.location.clone());
        if let Some(Location::Local(directory)) = loc_opt {
            self.open_context_menu(
                ev.position,
                ContextMenuTarget::PaneBackground { directory },
                cx,
            );
        }
    }

    pub fn open_context_menu(
        &mut self,
        position: Point<Pixels>,
        target: ContextMenuTarget,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = Some(ContextMenuState { position, target });
        cx.notify();
    }

    pub fn dismiss_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
        }
    }

    /// Runs `job` off the UI thread (launching and file work may block). Its message or error
    /// becomes a toast; `refresh` reloads the pane afterwards. A panicking job reports
    /// "`failed`: …".
    pub(super) fn spawn_shell_op(
        &self,
        failed: &'static str,
        refresh: bool,
        job: impl FnOnce() -> Result<Option<String>, String> + Send + 'static,
    ) {
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(job)
                .await
                .unwrap_or_else(|e| Err(format!("{failed}: {e}")));
            let _ = tx.unbounded_send(BgEvent::ShellOpFinished { result, refresh });
        });
    }

    pub fn open_terminal_at(&self, path: &Path) {
        let path = path.to_path_buf();
        let cmd = self.settings.terminal_command.clone();
        self.spawn_shell_op("Failed launching terminal", false, move || {
            open_terminal_here(&path, &cmd).map(|()| None)
        });
    }

    pub fn open_editor_at(&self, path: &Path) {
        let path = path.to_path_buf();
        let cmd = self.settings.editor_command.clone();
        self.spawn_shell_op("Failed launching editor", false, move || {
            open_in_editor(&path, &cmd).map(|()| None)
        });
    }

    pub fn open_item_local(&self, path: PathBuf) {
        let report = self.error_reporter();
        self.spawn_shell_op("Failed opening item", false, move || {
            open_item(&path, report).map(|()| None)
        });
    }

    /// Shows an error that a background thread reports later as an error toast.
    pub(super) fn error_reporter(&self) -> impl FnOnce(String) + Send + 'static {
        let tx = self.bg_tx.clone();
        move |err| {
            let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                result: Err(err),
                refresh: false,
            });
        }
    }

    /// The file Alt+Enter offers Open With for: the selected file, or in the disk analyzer the
    /// selected file node. Folders have no Open With.
    pub(super) fn open_with_target(&self) -> Option<PathBuf> {
        if self.is_disk_analyzer_active() {
            let da = &self.disk_analyzer;
            let (tree, id) = (da.tree.as_ref()?, da.selected_node?);
            return tree
                .full_path(id)
                .filter(|_| !tree.get(id).is_some_and(|n| n.is_dir()));
        }
        let entry = self.active_tab()?.model.pane.primary_selected_entry()?;
        (!entry.is_dir())
            .then(|| entry.location.as_local_path().map(Path::to_path_buf))
            .flatten()
    }

    pub fn open_with_for(&mut self, path: &Path) {
        let path_owned = path.to_path_buf();
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let listed = tokio::task::spawn_blocking({
                let p = path_owned.clone();
                move || list_open_with_apps(&p)
            })
            .await;
            let event = match listed {
                Ok(apps) => BgEvent::OpenWithAppsLoaded {
                    path: path_owned,
                    apps,
                },
                Err(err) => BgEvent::ShellOpFinished {
                    result: Err(format!("Cannot list applications: {err}")),
                    refresh: false,
                },
            };
            let _ = tx.unbounded_send(event);
        });
    }

    pub fn launch_open_with_app(
        &mut self,
        app: DesktopAppEntry,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.close_modal(cx);
        let terminal_command = self.settings.terminal_command.clone();
        self.spawn_shell_op("Failed launching app", false, move || {
            launch_with_desktop_app(&app, &path, &terminal_command).map(|()| None)
        });
    }

    pub fn all_custom_scripts(&self) -> Vec<CustomScript> {
        let mut out = self.settings.scripts.clone();
        for discovered in &self.discovered_scripts {
            if !out
                .iter()
                .any(|existing| existing.command == discovered.command)
            {
                out.push(discovered.clone());
            }
        }
        out
    }

    /// Runs `script`; one with `confirm = true` asks first.
    pub fn run_custom_script_action(
        &mut self,
        script: CustomScript,
        working_dir: PathBuf,
        selected_paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if script.confirm {
            self.active_modal = Some(ActiveModal::ConfirmScript {
                script: Box::new(script),
                working_dir,
                paths: selected_paths,
            });
            cx.notify();
            return;
        }
        self.launch_custom_script(&script, &working_dir, &selected_paths, cx);
    }

    /// Runs the script the open confirmation asks about.
    pub fn confirm_custom_script(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::ConfirmScript {
            script,
            working_dir,
            paths,
        }) = self.active_modal.take()
        else {
            return;
        };
        cx.notify();
        self.launch_custom_script(&script, &working_dir, &paths, cx);
    }

    fn launch_custom_script(
        &mut self,
        script: &CustomScript,
        working_dir: &Path,
        selected_paths: &[PathBuf],
        cx: &mut Context<Self>,
    ) {
        let term = self.settings.terminal_command.clone();
        match run_custom_script(script, working_dir, selected_paths, &term) {
            Ok(()) => {
                self.show_toast(
                    format!("Launched script \"{}\"", script.name),
                    ToastKind::Info,
                    cx,
                );
            }
            Err(err) => {
                self.show_toast(err, ToastKind::Error, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use file_manager_core::{EntryFlags, classify_extension};

    fn entry(path: &str, is_dir: bool) -> FileEntry {
        let (kind, type_label) = classify_extension("", is_dir, false);
        FileEntry {
            name: path.rsplit('/').next().unwrap().to_string(),
            extension: String::new(),
            location: Location::local(path),
            size: None,
            modified_secs: 0,
            created_secs: 0,
            flags: if is_dir {
                EntryFlags::IS_DIR
            } else {
                EntryFlags::empty()
            },
            kind,
            type_label,
        }
    }

    #[test]
    fn folders_and_archives_open_in_a_new_tab_other_files_do_not() {
        assert_eq!(
            new_tab_target(&entry("/data/photos", true)),
            Some(Location::local("/data/photos"))
        );
        assert_eq!(
            new_tab_target(&entry("/data/backup.tar.gz", false)),
            Some(Location::archive(Path::new("/data/backup.tar.gz"), ""))
        );
        assert_eq!(new_tab_target(&entry("/data/notes.txt", false)), None);
    }
}
