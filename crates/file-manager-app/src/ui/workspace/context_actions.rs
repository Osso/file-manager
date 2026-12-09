//! Context menus, shell commands, and custom scripts.

use super::*;

impl Workspace {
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
        match loc_opt {
            Some(Location::Local(directory)) => {
                self.open_context_menu(
                    ev.position,
                    ContextMenuTarget::PaneBackground { directory },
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
                refresh: false,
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
                refresh: false,
            });
        });
    }

    pub fn reveal_in_file_manager(&mut self, path: &Path, _cx: &mut Context<Self>) {
        let path_owned = path.to_path_buf();
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                reveal_in_file_manager(&path_owned).map(|()| None)
            })
            .await
            .unwrap_or_else(|e| Err(format!("Failed revealing in the file manager: {e}")));
            let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                result,
                refresh: false,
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
                refresh: false,
            });
        });
    }

    pub fn open_with_for(&mut self, path: &Path, _cx: &mut Context<Self>) {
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
                refresh: false,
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
