//! Toast notifications and modal blocking state.

use super::*;

impl Workspace {
    /// Shows `message` as an error, for code outside the workspace module.
    pub(crate) fn show_error_toast(&mut self, message: String, cx: &mut Context<Self>) {
        self.show_toast(message, ToastKind::Error, cx);
    }

    /// Shows `message` bottom-right. An error stays until clicked or dismissed with Escape,
    /// under the errors still shown; any other toast replaces the one that times out and clears
    /// itself after 3.2 s (user decision 2026-12-11).
    pub(super) fn show_toast(
        &mut self,
        message: impl Into<SharedString>,
        kind: ToastKind,
        cx: &mut Context<Self>,
    ) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let id = self.toast_seq;
        push_toast(
            &mut self.toasts,
            ToastBanner {
                message: message.into(),
                kind,
                id,
            },
        );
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

    /// Clears the toast `id` (`toast_seq` when it was shown) when it is still shown.
    pub(super) fn clear_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        let before = self.toasts.len();
        self.toasts.retain(|t| t.id != id);
        if self.toasts.len() != before {
            cx.notify();
        }
    }

    /// Escape with nothing else open: dismisses the newest error toast. Whether there was one.
    pub(super) fn dismiss_newest_error_toast(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(newest) = self.toasts.iter().rfind(|t| t.kind == ToastKind::Error) else {
            return false;
        };
        let id = newest.id;
        self.clear_toast(id, cx);
        true
    }

    /// Publish only a successful save. A failed edit must not leak into a later save.
    pub(super) fn save_settings(&mut self, cx: &mut Context<Self>) -> bool {
        let previous = self.saved_settings.clone();
        let audio_changed = self.settings.quicklook_video_muted
            != self.saved_settings.quicklook_video_muted
            || self.settings.quicklook_video_volume != self.saved_settings.quicklook_video_volume;
        let result = if AppSettings::config_changed_outside() {
            // Roll back now: an invalid external edit cannot be adopted on reload.
            self.settings.clone_from(&self.saved_settings);
            if let Some(bus) = cx.try_global::<AppCommandBus>() {
                let _ = bus.tx.unbounded_send(AppCommand::ReloadConfigFromDisk);
            }
            Err(
                "config.toml was changed outside File Manager: it is loaded again, and this \
                 change is not saved. Make the change again."
                    .to_owned(),
            )
        } else {
            persist_preferences(&mut self.settings, &mut self.saved_settings)
        };
        if let Err(err) = result {
            if audio_changed {
                self.restore_video_audio();
            }
            self.show_toast(err, ToastKind::Error, cx);
            return false;
        }
        super::favorites::sync_favorite_cursor(
            self.active_modal.as_mut(),
            &previous.pinned_folders,
            &self.settings.pinned_folders,
        );
        if let Some(bus) = cx.try_global::<AppCommandBus>() {
            let _ = bus
                .tx
                .unbounded_send(AppCommand::SettingsSaved(self.saved_settings.clone()));
        }
        true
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
    pub(in crate::ui) fn overlay_open(&self) -> bool {
        self.active_modal.is_some()
            || self.context_menu.is_some()
            || self.global_search.is_some()
            || self.bulk_rename.is_some()
            || self.command_palette.is_some()
            || !self.conflict_queue.is_empty()
    }
}

fn persist_preferences(
    current: &mut AppSettings,
    saved: &mut Arc<AppSettings>,
) -> Result<(), String> {
    if let Err(err) = current.save() {
        current.clone_from(saved);
        return Err(err);
    }
    *saved = Arc::new(current.clone());
    Ok(())
}

#[cfg(test)]
mod save_tests;

/// Errors kept on screen at once; an older one goes when another comes.
const MAX_ERROR_TOASTS: usize = 5;

/// Adds `toast` to `toasts`: a toast that times out replaces the one shown (it stays first,
/// above the errors); an error goes last, and the same message shown before moves there.
fn push_toast(toasts: &mut Vec<ToastBanner>, toast: ToastBanner) {
    if toast.kind == ToastKind::Error {
        toasts.retain(|t| t.message != toast.message);
        toasts.push(toast);
        let errors = toasts.iter().filter(|t| t.kind == ToastKind::Error).count();
        if errors > MAX_ERROR_TOASTS
            && let Some(oldest) = toasts.iter().position(|t| t.kind == ToastKind::Error)
        {
            toasts.remove(oldest);
        }
    } else {
        toasts.retain(|t| t.kind == ToastKind::Error);
        toasts.insert(0, toast);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toast(id: u64, kind: ToastKind, message: &str) -> ToastBanner {
        ToastBanner {
            message: message.to_string().into(),
            kind,
            id,
        }
    }

    fn shown(toasts: &[ToastBanner]) -> Vec<u64> {
        toasts.iter().map(|t| t.id).collect()
    }

    /// Errors stay under a later info toast and under each other; a new info toast replaces
    /// the old one; a repeated error moves down instead of showing twice.
    #[test]
    fn errors_stay_while_info_toasts_come_and_go() {
        let mut toasts = Vec::new();
        push_toast(
            &mut toasts,
            toast(1, ToastKind::Error, "Failed creating symlink"),
        );
        push_toast(&mut toasts, toast(2, ToastKind::Info, "Copied 1 item"));
        push_toast(&mut toasts, toast(3, ToastKind::Error, "Cannot paste here"));
        assert_eq!(shown(&toasts), [2, 1, 3]);
        push_toast(&mut toasts, toast(4, ToastKind::Success, "Extracted"));
        assert_eq!(shown(&toasts), [4, 1, 3]);
        push_toast(
            &mut toasts,
            toast(5, ToastKind::Error, "Failed creating symlink"),
        );
        assert_eq!(shown(&toasts), [4, 3, 5]);
    }

    /// Past MAX_ERROR_TOASTS errors the oldest goes.
    #[test]
    fn at_most_five_errors_show() {
        let mut toasts = Vec::new();
        for id in 1..=7 {
            push_toast(
                &mut toasts,
                toast(id, ToastKind::Error, &format!("error {id}")),
            );
        }
        assert_eq!(shown(&toasts), [3, 4, 5, 6, 7]);
    }
}
