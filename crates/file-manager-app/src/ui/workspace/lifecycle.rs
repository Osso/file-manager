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

    /// Saves the session and quits the application.
    pub fn request_app_quit(&mut self, window: Option<&Window>, cx: &mut Context<Self>) {
        self.save_session(window);
        if let Some(bus) = cx.try_global::<AppCommandBus>() {
            let _ = bus.tx.unbounded_send(AppCommand::ForceQuit);
        } else {
            cx.quit();
        }
    }

    /// Handles an external launch intent forwarded over the single-instance socket.
    pub fn handle_external_intent(
        &mut self,
        intent: LaunchIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.activate_window();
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
            LaunchIntent::FilePicker(_) => {}
        }
    }
}
