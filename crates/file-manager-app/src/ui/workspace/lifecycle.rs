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
            .expect("failed to spawn file-manager-vol-refresh thread");
    }

    /// Saves the session and quits the application.
    pub fn request_app_quit(&mut self, window: Option<&Window>, cx: &mut Context<Self>) {
        // Quitting a picker chooses nothing: the caller must see a cancel.
        if self.file_picker.is_some() {
            self.cancel_file_picker();
        }
        self.save_session(window, cx);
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
        if matches!(intent, LaunchIntent::FilePicker(_)) {
            return;
        }
        let (location, select) = launch_target(&intent).unwrap_or((Location::home(), None));
        self.show_location(location, select, window, cx);
    }
}
