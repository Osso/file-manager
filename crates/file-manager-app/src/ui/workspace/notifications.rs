//! Toast notifications and modal blocking state.

use super::*;

impl Workspace {
    /// Shows `message` in the bottom-right banner; it clears itself after 3.2 s unless a newer
    /// toast replaced it.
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
        cx.spawn(async move |weak, cx| {
            smol_sleep(Duration::from_millis(3200)).await;
            let _ = weak.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|t| t.id == id) {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn is_modal_blocking(&self) -> bool {
        self.active_modal.is_some()
            || self.global_search.is_some()
            || self.bulk_rename.is_some()
            || self.command_palette.is_some()
            || !self.conflict_queue.is_empty()
    }
}
