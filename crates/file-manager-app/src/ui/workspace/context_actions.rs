//! Context menus and shell commands.

use super::*;

/// Where "Open in New Tab" goes for `entry`: a folder, or an archive browsed as a folder.
pub(crate) fn new_tab_target(entry: &FileEntry) -> Option<Location> {
    if entry.is_dir() {
        return Some(entry.location.clone());
    }
    let path = entry.location.as_local_path()?;
    is_supported_archive(path).then(|| Location::archive(path, ""))
}

/// `paths` as plain text, one per line: the Copy Path clipboard text. A path that is not UTF-8
/// (clipboard text is) or holds a line break (it would read as two paths) cannot be copied
/// as it is: the error names it, and nothing is copied.
fn path_lines(paths: &[PathBuf]) -> Result<String, String> {
    let lines = paths
        .iter()
        .map(|path| match path.to_str() {
            Some(text) if !text.contains(['\r', '\n']) => Ok(text),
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

/// Keep the original bytes until `path_lines` validates the whole selection.
fn copied_path(location: &Location) -> Option<PathBuf> {
    match location {
        Location::Local(path) => Some(path.clone()),
        Location::Archive {
            archive_path,
            inner_path,
        } => Some(archive_path.join(inner_path.as_path())),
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

    /// Opens `path` in a new window through the same routing as a second launch.
    pub fn open_in_new_window(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        Self::send_app_command(AppCommand::OpenNewWindow(Box::new(path)), cx);
    }

    /// Shows the Properties dialog for `path`.
    pub fn open_properties(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.active_modal = Some(ActiveModal::Properties {
            path: path.to_path_buf(),
        });
        self.modal_subs.clear();
        cx.notify();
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
            if pane.selection.contains(vis_idx) {
                // The selection stays; the menu's single-item actions (Quick Look, Open of an
                // archive member) act on the cursor row, which must be the clicked one.
                pane.selection.cursor = Some(vis_idx);
            } else {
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

    /// Shift+F10 or the Menu key: the menu of the selection, under the cursor row (which must
    /// be a selected one: the single-item actions act on it), or of the folder when nothing is
    /// selected.
    pub(super) fn open_context_menu_from_keyboard(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let pane = &mut tab.model.pane;
        let selected = pane
            .selection
            .cursor
            .filter(|&i| pane.selection.contains(i));
        let row = selected.or_else(|| pane.selection.selected.iter().next().copied());
        pane.selection.cursor = row.or(pane.selection.cursor);
        let entry = row.and_then(|idx| pane.visible_entry(idx).cloned());
        let directory = pane.location.as_local_path().map(Path::to_path_buf);
        let position = self.keyboard_menu_position(row);
        let target = match (entry, directory) {
            (Some(entry), _) => ContextMenuTarget::Entry { entry },
            (None, Some(directory)) => ContextMenuTarget::PaneBackground { directory },
            (None, None) => return,
        };
        self.open_context_menu(position, target, cx);
    }

    pub fn open_context_menu(
        &mut self,
        position: Point<Pixels>,
        target: ContextMenuTarget,
        cx: &mut Context<Self>,
    ) {
        let highlighted_row = crate::ui::context_menu::initial_menu_highlight(self, &target);
        self.context_menu = Some(ContextMenuState {
            position,
            target,
            highlighted_row,
        });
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
        let report = self.error_reporter();
        self.spawn_shell_op("Failed launching terminal", false, move || {
            open_terminal_here(&path, &cmd, report).map(|()| None)
        });
    }

    pub fn open_editor_at(&self, path: &Path) {
        let path = path.to_path_buf();
        let cmd = self.settings.editor_command.clone();
        let report = self.error_reporter();
        self.spawn_shell_op("Failed launching editor", false, move || {
            open_in_editor(&path, &cmd, report).map(|()| None)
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
        let ticket = *self.pending_open_with.get_or_insert_with(Uuid::new_v4);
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
                    ticket,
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
        let report = self.error_reporter();
        self.spawn_shell_op("Failed launching app", false, move || {
            launch_with_desktop_app(&app, &path, &terminal_command, report).map(|()| None)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use file_manager_core::{EntryFlags, classify_extension};

    #[test]
    fn copy_path_text_is_plain_paths_one_per_line() {
        let paths = [PathBuf::from("/dir/a.txt"), PathBuf::from("/dir/b c.txt")];
        assert_eq!(path_lines(&paths).unwrap(), "/dir/a.txt\n/dir/b c.txt");
    }

    #[test]
    fn copy_path_refuses_a_path_it_cannot_copy_as_it_is() {
        use std::os::unix::ffi::OsStrExt as _;
        let latin1 = PathBuf::from(std::ffi::OsStr::from_bytes(b"/dir/caf\xe9.txt"));
        let lines = [PathBuf::from("/dir/a.txt"), latin1];
        assert_eq!(
            path_lines(&lines),
            Err("Path not copied: \"/dir/caf\u{FFFD}.txt\" is not UTF-8 text".to_string())
        );
        for name in ["two\nlines", "two\rlines", "trailing\r"] {
            let paths = [PathBuf::from("/dir").join(name), PathBuf::from("/dir/b")];
            let message = format!("Path not copied: \"/dir/{name}\" holds a line break");
            assert_eq!(path_lines(&paths), Err(message));
        }
    }

    fn entry(path: &str, is_dir: bool) -> FileEntry {
        let (kind, type_label) = classify_extension("", is_dir, false);
        FileEntry {
            name: path.rsplit('/').next().unwrap().to_string(),
            extension: String::new(),
            location: Location::local(path),
            size: None,
            modified_secs: 0,
            created_secs: 0,
            preview_stamp: PreviewStamp::default(),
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
