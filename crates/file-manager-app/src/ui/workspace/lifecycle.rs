//! Window lifecycle and external intents.

use super::*;

impl Workspace {
    pub(super) fn refresh_volumes_async(&self) {
        let tx = self.bg_tx.clone();
        std::thread::Builder::new()
            .name("file-manager-vol-refresh".to_string())
            .spawn(move || {
                let volumes = list_volumes();
                let locked_luks = list_locked_luks_volumes();
                let _ = tx.unbounded_send(BgEvent::StartupVolumesReady(volumes, locked_luks));
            })
            .ok();
    }

    /// Saves state and releases transient preview/thumbnail memory before hiding the pre-warmed
    /// window to the System Tray so idle background RAM/VRAM stays minimal.
    pub fn prepare_for_background_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_session(Some(window));
        self.context_menu = None;
        self.quicklook_open = false;
        self.stop_video_playback();
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.preview_location = None;
        let prev_payload = std::mem::replace(&mut self.preview_payload, PreviewPayload::Loading);
        match prev_payload {
            PreviewPayload::Image { image, .. }
            | PreviewPayload::Pdf { image, .. }
            | PreviewPayload::ShellThumbnail { image, .. } => {
                let _ = window.drop_image(image);
            }
            _ => {}
        }
        for (_, (img, _, _)) in self.pdf_page_cache.drain() {
            let _ = window.drop_image(img);
        }
        for img in self.thumbnails.clear_and_drain_images() {
            let _ = window.drop_image(img);
        }
        for img in self.stale_gpu_images.drain(..) {
            let _ = window.drop_image(img);
        }
        cx.notify();
    }

    /// Refreshes state and applies any incoming launch target immediately when waking a hidden
    /// pre-warmed window from the System Tray or `Win+E`.
    pub fn on_revealed_from_background(
        &mut self,
        intent: Option<LaunchIntent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.system_is_dark = system_prefers_dark_mode();
        let palette = self.palette();
        apply_backdrop_to_window(window, self.settings.window_backdrop, palette.is_dark);
        self.refresh_volumes_async();
        match intent {
            Some(LaunchIntent::OpenLocation(path))
            | Some(LaunchIntent::OpenNewWindow {
                location: Some(path),
                ..
            }) => {
                self.handle_external_intent(LaunchIntent::OpenLocation(path), window, cx);
            }
            Some(LaunchIntent::SelectFile(path))
            | Some(LaunchIntent::OpenNewWindow {
                select_file: Some(path),
                ..
            }) => {
                self.handle_external_intent(LaunchIntent::SelectFile(path), window, cx);
            }
            Some(LaunchIntent::DelegateToWindowsExplorer(raw)) => {
                let _ = file_manager_platform::delegate_to_windows_explorer(&raw);
            }
            Some(LaunchIntent::EnableDefaultExplorer { intercept_win_e }) => {
                self.settings.intercept_win_e = intercept_win_e;
                self.enable_default_file_manager(cx);
            }
            Some(LaunchIntent::RestoreDefaultExplorer) => {
                self.restore_default_file_manager(cx);
            }
            _ => {
                if !self.settings.restore_tabs_on_startup {
                    self.tabs.truncate(1);
                    self.active_tab_index = 0;
                    self.navigate_pane(Location::home(), window, cx);
                } else {
                    self.ensure_active_tab_loaded(cx);
                    self.refresh_visible_panes(cx);
                }
            }
        }
        self.sync_preview_for_selection(cx);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// Requests a true application exit (bypassing hide-to-tray in `on_window_should_close`).
    pub fn request_app_quit(&mut self, window: Option<&Window>, cx: &mut Context<Self>) {
        self.save_session(window);
        if let Some(bus) = cx.try_global::<AppCommandBus>() {
            bus.force_quit.store(true, Ordering::Release);
            let _ = bus.tx.unbounded_send(AppCommand::ForceQuit);
        } else {
            cx.quit();
        }
    }

    /// Handles an external launch intent forwarded over the single-instance Named Pipe.
    pub fn handle_external_intent(
        &mut self,
        intent: LaunchIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.activate_window();
        bring_current_process_window_to_front();
        let open_in_tab = self.settings.show_tabs;
        match intent {
            LaunchIntent::OpenLocation(path)
            | LaunchIntent::OpenNewWindow {
                location: Some(path),
                ..
            } => {
                let target = Location::local(path);
                if open_in_tab {
                    self.open_new_tab(target, window, cx);
                } else {
                    self.navigate_pane(target, window, cx);
                }
            }
            LaunchIntent::SelectFile(path)
            | LaunchIntent::OpenNewWindow {
                select_file: Some(path),
                ..
            } => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                let parent = path
                    .parent()
                    .map(Location::local)
                    .unwrap_or_else(Location::home);
                if open_in_tab {
                    self.open_tab_with_selection(parent, name, window, cx);
                } else {
                    if let Some(tab) = self.active_tab_mut() {
                        tab.model.pane.pending_select_name = name;
                    }
                    self.navigate_pane(parent, window, cx);
                }
            }
            LaunchIntent::OpenDefault
            | LaunchIntent::OpenNewWindow {
                location: None,
                select_file: None,
            } => {
                if open_in_tab {
                    self.open_new_tab(Location::home(), window, cx);
                } else {
                    self.navigate_pane(Location::home(), window, cx);
                }
            }
            LaunchIntent::DelegateToWindowsExplorer(raw) => {
                let _ = file_manager_platform::delegate_to_windows_explorer(&raw);
            }
            LaunchIntent::EnableDefaultExplorer { intercept_win_e } => {
                self.settings.intercept_win_e = intercept_win_e;
                self.enable_default_file_manager(cx);
            }
            LaunchIntent::RestoreDefaultExplorer => {
                self.restore_default_file_manager(cx);
            }
            LaunchIntent::StartBackground
            | LaunchIntent::RunWinEDaemon
            | LaunchIntent::StopWinEDaemon
            | LaunchIntent::FilePicker(_) => {}
        }
    }
}
