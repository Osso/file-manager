//! Context menus, shell commands, and custom scripts.

use super::*;

impl Workspace {
    pub fn handle_entry_right_click(
        &mut self,
        side: PaneSide,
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
            tab.model.active_pane = side;
            let pane = tab.model.pane_mut(side);
            if !pane.selection.contains(vis_idx) {
                pane.selection.select_only(vis_idx);
                pane.recompute_selection_bytes();
            }
            pane.visible_entry(vis_idx).cloned()
        };

        self.sync_preview_for_selection(cx);

        // By default Shift + Right Click invokes the native Windows Shell menu directly.
        // When `native_context_menu_default` is enabled, Right Click and Shift + Right Click swap.
        if ev.modifiers.shift ^ self.settings.native_context_menu_default {
            let paths = self.selected_local_paths(side);
            if !paths.is_empty() {
                self.show_native_windows_menu(paths, cx);
                return;
            }
        }

        if let Some(entry) = entry_opt {
            self.open_context_menu(ev.position, ContextMenuTarget::Entry { side, entry }, cx);
        }
    }

    pub fn open_pane_bg_context_menu(
        &mut self,
        side: PaneSide,
        ev: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let loc_opt = self
            .active_tab()
            .map(|t| t.model.pane(side).location.clone());
        match loc_opt {
            Some(Location::Local(directory)) => {
                self.set_active_pane(side, cx);
                if ev.modifiers.shift ^ self.settings.native_context_menu_default {
                    self.context_menu = None;
                    self.show_native_windows_bg_menu(directory, cx);
                    return;
                }
                self.open_context_menu(
                    ev.position,
                    ContextMenuTarget::PaneBackground { side, directory },
                    cx,
                );
            }
            _ => {}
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

    pub fn show_native_windows_menu(&mut self, paths: Vec<PathBuf>, _cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let (x, y) = cursor_screen_pos();
        let tx = self.bg_tx.clone();
        self.shell_worker
            .show_native_context_menu(paths, x, y, move |res| {
                let _ = tx.unbounded_send(BgEvent::NativeShellMenuDone(res));
            });
    }

    pub fn show_native_windows_bg_menu(&mut self, directory: PathBuf, _cx: &mut Context<Self>) {
        let (x, y) = cursor_screen_pos();
        let tx = self.bg_tx.clone();
        self.shell_worker
            .show_native_background_context_menu(directory, x, y, move |res| {
                let _ = tx.unbounded_send(BgEvent::NativeShellMenuDone(res));
            });
    }

    pub fn open_terminal_at(&mut self, path: &Path, _cx: &mut Context<Self>) {
        let path_owned = path.to_path_buf();
        let cmd = self.settings.terminal_command.clone();
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                open_terminal_here(&path_owned, &cmd).map(|()| None)
            })
            .await
            .unwrap_or_else(|e| Err(format!("Failed launching terminal: {e}")));
            let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                result,
                refresh_side: None,
            });
        });
    }

    pub fn open_editor_at(&mut self, path: &Path, _cx: &mut Context<Self>) {
        let path_owned = path.to_path_buf();
        let cmd = self.settings.editor_command.clone();
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                open_in_editor(&path_owned, &cmd).map(|()| None)
            })
            .await
            .unwrap_or_else(|e| Err(format!("Failed launching editor: {e}")));
            let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                result,
                refresh_side: None,
            });
        });
    }

    pub fn reveal_in_windows_explorer(&mut self, path: &Path, _cx: &mut Context<Self>) {
        let path_owned = path.to_path_buf();
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                reveal_in_windows_explorer(&path_owned).map(|()| None)
            })
            .await
            .unwrap_or_else(|e| Err(format!("Failed launching Windows Explorer: {e}")));
            let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                result,
                refresh_side: None,
            });
        });
    }

    pub fn show_properties_for(&mut self, path: &Path, _cx: &mut Context<Self>) {
        let tx = self.bg_tx.clone();
        self.shell_worker
            .show_properties(path.to_path_buf(), move |res| {
                let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                    result: res.map(|()| None),
                    refresh_side: None,
                });
            });
    }

    pub fn open_item_local(&self, path: PathBuf) {
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || open_item(&path).map(|()| None))
                .await
                .unwrap_or_else(|e| Err(format!("Failed opening item: {e}")));
            let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                result,
                refresh_side: None,
            });
        });
    }

    pub fn open_with_for(&mut self, path: &Path, _cx: &mut Context<Self>) {
        if cfg!(target_os = "linux") {
            let path_owned = path.to_path_buf();
            let tx = self.bg_tx.clone();
            tokio_runtime().spawn(async move {
                let apps = tokio::task::spawn_blocking({
                    let p = path_owned.clone();
                    move || list_open_with_apps(&p)
                })
                .await
                .unwrap_or_default();
                let _ = tx.unbounded_send(BgEvent::OpenWithAppsLoaded {
                    path: path_owned,
                    apps,
                });
            });
            return;
        }
        let tx = self.bg_tx.clone();
        self.shell_worker.open_with(path.to_path_buf(), move |res| {
            let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                result: res.map(|()| None),
                refresh_side: None,
            });
        });
    }

    pub fn launch_open_with_app(
        &mut self,
        app: DesktopAppEntry,
        path: PathBuf,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_modal(cx);
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                launch_with_desktop_app(&app, &path).map(|()| None)
            })
            .await
            .unwrap_or_else(|e| Err(format!("Failed launching app: {e}")));
            let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                result,
                refresh_side: None,
            });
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

    pub fn run_custom_script_action(
        &mut self,
        script: CustomScript,
        working_dir: PathBuf,
        selected_paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let term = self.settings.terminal_command.clone();
        match run_custom_script(&script, &working_dir, &selected_paths, &term) {
            Ok(()) => {
                self.set_toast_simple(
                    format!("Launched script \"{}\"", script.name),
                    ToastKind::Info,
                    cx,
                );
            }
            Err(err) => {
                self.set_toast_simple(err, ToastKind::Error, cx);
            }
        }
    }
}
