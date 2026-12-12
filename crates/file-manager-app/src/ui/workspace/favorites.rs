//! Favorites modal (Ctrl+F): jump to a pinned folder by its key.

use super::*;
use crate::ui::stepped_row;

/// A quit question can cover Favorites while the pins change in another window.
pub(super) fn sync_favorite_cursor(
    modal: Option<&mut ActiveModal>,
    before: &[PathBuf],
    after: &[PathBuf],
) {
    let modal = match modal {
        Some(ActiveModal::ConfirmQuitTransfers { interrupted, .. }) => interrupted.as_deref_mut(),
        other => other,
    };
    let Some(ActiveModal::Favorites { cursor, scroll }) = modal else {
        return;
    };
    if before == after {
        return;
    }
    let retained = before
        .get(*cursor)
        .and_then(|path| after.iter().position(|p| p == path));
    *cursor = retained.unwrap_or_else(|| (*cursor).min(after.len().saturating_sub(1)));
    if !after.is_empty() {
        scroll.scroll_to_item(*cursor);
    }
}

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

    /// The highlight follows the reordered folder only after the save succeeds.
    fn move_highlighted_favorite(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(ActiveModal::Favorites { cursor, .. }) = &self.active_modal else {
            return;
        };
        let pins = &self.settings.pinned_folders;
        let neighbour = match key {
            "up" => cursor.checked_sub(1),
            "down" => cursor.checked_add(1),
            _ => None,
        };
        if let (Some(path), Some(to)) = (pins.get(*cursor), neighbour.and_then(|i| pins.get(i))) {
            self.reorder_pinned_folder(path.clone(), to.clone(), cx);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn favorites(cursor: usize) -> ActiveModal {
        ActiveModal::Favorites {
            cursor,
            scroll: ScrollHandle::new(),
        }
    }

    #[test]
    fn favorite_highlight_follows_a_reordered_folder_behind_quit() {
        let pins = ["/one", "/two", "/three"].map(PathBuf::from);
        let moved = ["/three", "/one", "/two"].map(PathBuf::from);
        let mut quit = ActiveModal::quit_prompt(1, QuitScope::Window, Some(favorites(2)));
        sync_favorite_cursor(Some(&mut quit), &pins, &moved);
        assert!(matches!(
            quit.dismiss_quit(),
            Some(ActiveModal::Favorites { cursor: 0, .. })
        ));
    }

    #[test]
    fn removed_favorite_keeps_its_row_or_the_last_remaining_one() {
        let pins = ["/one", "/two", "/three", "/four"].map(PathBuf::from);
        let remaining = ["/one", "/three", "/four"].map(PathBuf::from);
        let mut modal = favorites(1);
        sync_favorite_cursor(Some(&mut modal), &pins, &remaining);
        assert!(matches!(modal, ActiveModal::Favorites { cursor: 1, .. }));
        let mut modal = favorites(3);
        sync_favorite_cursor(Some(&mut modal), &pins, &pins[..2]);
        assert!(matches!(modal, ActiveModal::Favorites { cursor: 1, .. }));
        sync_favorite_cursor(Some(&mut modal), &pins[..2], &[]);
        sync_favorite_cursor(Some(&mut modal), &[], &pins);
        assert!(matches!(modal, ActiveModal::Favorites { cursor: 0, .. }));
    }
}
