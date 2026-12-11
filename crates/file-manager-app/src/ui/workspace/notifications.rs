//! Toast notifications and modal blocking state.

use super::*;

impl Workspace {
    /// Shows `message` as an error, for code outside the workspace module.
    pub(crate) fn show_error_toast(&mut self, message: String, cx: &mut Context<Self>) {
        self.show_toast(message, ToastKind::Error, cx);
    }

    /// Shows `message` in the bottom-right banner, replacing any toast shown. An error stays until
    /// clicked or dismissed with Escape; any other toast clears itself after 3.2 s.
    pub(super) fn show_toast(
        &mut self,
        message: impl Into<SharedString>,
        kind: ToastKind,
        cx: &mut Context<Self>,
    ) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let id = self.toast_seq;
        self.toast = Some(ToastBanner {
            message: message.into(),
            kind,
            id,
        });
        cx.notify();
        if kind == ToastKind::Error {
            return;
        }
        cx.spawn(async move |weak, cx| {
            smol_sleep(Duration::from_millis(3200)).await;
            let _ = weak.update(cx, |this, cx| this.clear_toast(id, cx));
        })
        .detach();
    }

    /// Clears the toast `id` (`toast_seq` when it was shown) unless another replaced it.
    pub(super) fn clear_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.toast.as_ref().is_some_and(|t| t.id == id) {
            self.toast = None;
            cx.notify();
        }
    }

    /// Writes `config.toml` and gives the settings to the other windows; a failure is shown as
    /// an error toast instead of being dropped. Returns whether the file was written.
    pub(super) fn save_settings(&mut self, cx: &mut Context<Self>) -> bool {
        // The file wins: its edit loads now, and this change is not written over it.
        if AppSettings::config_changed_outside() {
            self.show_toast(
                "config.toml was changed outside File Manager: it is loaded again, and this \
                 change is not saved. Make the change again.",
                ToastKind::Error,
                cx,
            );
            if let Some(bus) = cx.try_global::<AppCommandBus>() {
                let _ = bus.tx.unbounded_send(AppCommand::ReloadConfigFromDisk);
            }
            return false;
        }
        match self.settings.save() {
            Ok(()) => {
                if let Some(bus) = cx.try_global::<AppCommandBus>() {
                    let settings = Box::new(self.settings.clone());
                    let _ = bus.tx.unbounded_send(AppCommand::SettingsSaved(settings));
                }
                true
            }
            Err(err) => {
                self.show_toast(err, ToastKind::Error, cx);
                false
            }
        }
    }

    pub fn is_modal_blocking(&self) -> bool {
        self.overlay_open() || self.transfer_cursor().is_some()
    }

    /// Closes the context menu, Quick Look (and its video), any dialog and every overlay, so
    /// that global search, bulk rename or the palette can open alone.
    pub(super) fn close_overlays(&mut self) {
        self.context_menu = None;
        self.quicklook_open = false;
        self.stop_video_playback();
        self.active_modal = None;
        self.modal_subs.clear();
        self.drop_global_search();
        self.bulk_rename = None;
        self.bulk_rename_subs.clear();
        self.command_palette = None;
        self.command_palette_subs.clear();
    }

    /// A dialog, menu, search, palette, bulk rename or conflict prompt is open.
    pub(super) fn overlay_open(&self) -> bool {
        self.active_modal.is_some()
            || self.context_menu.is_some()
            || self.global_search.is_some()
            || self.bulk_rename.is_some()
            || self.command_palette.is_some()
            || !self.conflict_queue.is_empty()
    }
}
