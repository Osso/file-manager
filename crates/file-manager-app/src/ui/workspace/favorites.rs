//! Favorites modal (Ctrl+F): jump to a pinned folder by its key.

use super::*;
use crate::ui::stepped_row;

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
        self.active_modal = Some(ActiveModal::Favorites {
            cursor: 0,
            scroll: ScrollHandle::new(),
        });
        // Keys reach the modal through the workspace key handler.
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// A folder's key opens it. ↑ / ↓ move the highlight, Enter opens the highlighted folder,
    /// Delete unpins it and Alt+↑ / Alt+↓ move it in the list. Unbound keys do nothing; Escape
    /// closes through `CancelOrDismiss`.
    /// Alt+Up / Alt+Down in Favorites: moves the highlighted favorite one place; it stays
    /// highlighted.
    fn move_highlighted_favorite(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(ActiveModal::Favorites { cursor, scroll }) = &mut self.active_modal else {
            return;
        };
        let count = self.settings.pinned_folders.len();
        let neighbour = match key {
            "up" => cursor.checked_sub(1),
            "down" => Some(*cursor + 1).filter(|&i| i < count),
            _ => None,
        };
        let highlighted = self.settings.pinned_folders.get(*cursor).cloned();
        if let (Some(index), Some(path)) = (neighbour, highlighted) {
            let to = self.settings.pinned_folders[index].clone();
            *cursor = index;
            scroll.scroll_to_item(index);
            self.reorder_pinned_folder(path, to, cx);
        }
    }

    pub(super) fn handle_favorites_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        if mods.alt && !mods.control && !mods.platform && !mods.shift {
            return self.move_highlighted_favorite(key, cx);
        }
        let Some(ActiveModal::Favorites { cursor, scroll }) = &mut self.active_modal else {
            return;
        };
        let count = self.settings.pinned_folders.len();
        let highlighted = self.settings.pinned_folders.get(*cursor).cloned();
        if mods.control || mods.alt || mods.platform || mods.function {
            return;
        }
        // Shift only types a key: `G` is a favorite of its own (keys are case-sensitive).
        if mods.shift {
            return self.open_favorite_for_key(ev, window, cx);
        }
        match key {
            "enter" => {
                if let Some(path) = highlighted {
                    self.open_favorite(path, window, cx);
                }
                return;
            }
            "delete" => {
                if let Some(path) = highlighted {
                    *cursor = (*cursor).min(count.saturating_sub(2));
                    self.unpin_folder(&path, cx);
                }
                return;
            }
            _ => {}
        }
        if let Some(index) = stepped_row(Some(*cursor), count, key) {
            *cursor = index;
            scroll.scroll_to_item(index);
            cx.notify();
            return;
        }
        self.open_favorite_for_key(ev, window, cx);
    }

    /// Opens the favorite whose key is the typed character, if any.
    fn open_favorite_for_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
