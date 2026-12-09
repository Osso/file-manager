//! Favorites modal (Ctrl+F): jump to a pinned folder by its key.

use super::*;

impl Workspace {
    pub(super) fn open_favorites(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        // The Open/Save picker keeps its original Ctrl+F: focus the folder filter.
        if self.file_picker.is_some() {
            self.focus_filter(window, cx);
            return;
        }
        self.active_modal = Some(ActiveModal::Favorites);
        // Keys reach the modal through the workspace key handler.
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// Unbound keys do nothing; Escape closes through `CancelOrDismiss`.
    pub(super) fn handle_favorites_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = ev.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform {
            return;
        }
        let mut chars = ev.keystroke.key_char.as_deref().unwrap_or_default().chars();
        let (Some(key), None) = (chars.next(), chars.next()) else {
            return;
        };
        if let Some(path) = self.settings.favorite_for_key(key).map(Path::to_path_buf) {
            self.open_favorite(path, window, cx);
        }
    }

    pub fn open_favorite(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.close_modal(cx);
        self.navigate_pane(Location::local(path), window, cx);
        self.focus_handle.focus(window, cx);
    }

    /// Shows the filter box and focuses it.
    pub(super) fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab_mut() {
            let ui = &mut tab.ui;
            ui.filter_open = true;
            let input = ui.filter_input.clone();
            input.update(cx, |s, cx| s.focus(window, cx));
            cx.notify();
        }
    }
}
