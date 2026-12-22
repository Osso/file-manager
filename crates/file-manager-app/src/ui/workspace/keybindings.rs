//! The Keybindings page of Settings, and saving the keys changed there.

use gpui_widgets::shortcuts::Changes;

use super::*;

impl Workspace {
    fn shows_keybindings(&self) -> bool {
        matches!(self.active_modal, Some(ActiveModal::Settings))
            && self.settings_category == SettingsCategory::Keybindings
            && self.conflict_queue.is_empty()
    }

    /// The page lives while it shows: when it goes, a key being recorded goes with it, and a
    /// new one has the theme's colors.
    pub(super) fn sync_shortcuts_page(&mut self, cx: &mut Context<Self>) {
        if !self.shows_keybindings() {
            self.shortcuts_page = None;
        } else if self.shortcuts_page.is_none() {
            let scroll = self.settings_scroll().clone();
            self.shortcuts_page = Some(cx.new(|cx| {
                let mut page = ShortcutsPage::new(cx);
                page.track_scroll(&scroll);
                page
            }));
        }
    }

    pub(crate) fn save_keybindings(
        &mut self,
        changes: Changes,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.settings.keybindings = changes;
        anyhow::ensure!(self.save_settings(cx), "The change is not saved.");
        Ok(())
    }

    /// Escape: closes the question before Settings. Whether there was one.
    pub(super) fn dismiss_keybinding_question(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.shortcuts_page
            .as_ref()
            .is_some_and(|page| page.update(cx, |page, cx| page.cancel_question(window, cx)))
    }
}
