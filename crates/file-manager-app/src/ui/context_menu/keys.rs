//! Keyboard highlight for an open context menu.
//!
//! Pure stepping over the row list, plus the workspace entry points that apply it.
//! The menu is flat (no submenus), so Left/Right do nothing; every key is swallowed
//! while the menu is open so nothing reaches the file list behind it.

use super::*;

/// The first item row (not a separator), or `None` when the menu has none.
pub(super) fn first_item_row(rows: &[MenuRow]) -> Option<usize> {
    rows.iter().position(is_item)
}

fn is_item(row: &MenuRow) -> bool {
    matches!(row, MenuRow::Item { .. })
}

/// One item row down (or up) from `current`, skipping separators and wrapping at both ends.
/// `current` may be stale (rows are rebuilt every frame) or `None`: the step then lands on
/// the next item row in that direction (from `None`, the first or last). `None` only when
/// no row is an item.
pub(super) fn stepped_highlight(
    rows: &[MenuRow],
    current: Option<usize>,
    down: bool,
) -> Option<usize> {
    let items: Vec<usize> = (0..rows.len()).filter(|&i| is_item(&rows[i])).collect();
    let (first, last) = (*items.first()?, *items.last()?);
    Some(match (current, down) {
        (None, true) => first,
        (None, false) => last,
        (Some(current), true) => items
            .iter()
            .copied()
            .find(|&i| i > current)
            .unwrap_or(first),
        (Some(current), false) => items
            .iter()
            .rev()
            .copied()
            .find(|&i| i < current)
            .unwrap_or(last),
    })
}

impl Workspace {
    /// The rows of the open menu, rebuilt exactly as the render builds them.
    fn open_menu_rows(&self) -> Option<Vec<MenuRow>> {
        let menu = self.context_menu.as_ref()?;
        Some(build_rows(self, &menu.target))
    }

    /// Highlights `row_idx` when it is an item; hover and arrow keys share this state,
    /// so the two never show two highlighted rows.
    pub(crate) fn set_menu_highlight(&mut self, row_idx: usize, cx: &mut Context<Self>) {
        let is_item_row = self
            .open_menu_rows()
            .and_then(|rows| rows.get(row_idx).map(is_item))
            .unwrap_or(false);
        if !is_item_row {
            return;
        }
        if let Some(menu) = &mut self.context_menu
            && menu.highlighted_row != Some(row_idx)
        {
            menu.highlighted_row = Some(row_idx);
            cx.notify();
        }
    }

    /// Up/Down (and Home/End) move the menu highlight, wrapping at the ends; unmodified
    /// Enter runs the highlighted row exactly as a click does (dismiss, then execute).
    /// Every key is taken while the menu is open: nothing may move the file list behind
    /// it. Escape is deliberately not handled here — `CancelOrDismiss` closes the menu.
    pub fn handle_context_menu_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rows) = self.open_menu_rows() else {
            return;
        };
        if ev.keystroke.modifiers.modified() {
            return;
        }
        let current = self
            .context_menu
            .as_ref()
            .and_then(|menu| menu.highlighted_row);
        let next = match ev.keystroke.key.as_str() {
            "down" => stepped_highlight(&rows, current, true),
            "up" => stepped_highlight(&rows, current, false),
            "home" => first_item_row(&rows),
            "end" => stepped_highlight(&rows, None, false),
            "enter" => return self.run_highlighted_menu_row(&rows, current, window, cx),
            _ => None,
        };
        if let Some(index) = next
            && let Some(menu) = &mut self.context_menu
        {
            menu.highlighted_row = Some(index);
            cx.notify();
        }
    }

    /// Runs the highlighted row like a click: dismiss the menu first, then execute.
    /// A missing highlight, or one on a separator (rows changed since it was set) runs nothing.
    fn run_highlighted_menu_row(
        &mut self,
        rows: &[MenuRow],
        highlighted: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = highlighted
            .and_then(|index| rows.get(index))
            .and_then(|row| match row {
                MenuRow::Item { action, .. } => Some(action.clone()),
                _ => None,
            });
        let Some(action) = action else {
            return;
        };
        self.dismiss_context_menu(cx);
        execute_action(self, action, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &'static str) -> MenuRow {
        MenuRow::item(
            id,
            id,
            LucideIcon::Copy,
            MenuAction::Clipboard(ClipboardAction::CopySelected),
        )
    }

    /// [separator, item, separator, item, item, separator] — items at 1, 3, 4.
    fn fixture() -> Vec<MenuRow> {
        vec![
            MenuRow::Separator,
            item("a"),
            MenuRow::Separator,
            item("b"),
            item("c"),
            MenuRow::Separator,
        ]
    }

    #[test]
    fn the_highlight_steps_over_separators_and_wraps() {
        let rows = fixture();
        assert_eq!(first_item_row(&rows), Some(1));
        assert_eq!(stepped_highlight(&rows, Some(1), true), Some(3));
        assert_eq!(stepped_highlight(&rows, Some(3), true), Some(4));
        assert_eq!(stepped_highlight(&rows, Some(4), true), Some(1));
        assert_eq!(stepped_highlight(&rows, Some(1), false), Some(4));
        assert_eq!(stepped_highlight(&rows, Some(3), false), Some(1));
    }

    #[test]
    fn the_highlight_steps_from_none_and_from_stale_rows() {
        let rows = fixture();
        assert_eq!(stepped_highlight(&rows, None, true), Some(1));
        assert_eq!(stepped_highlight(&rows, None, false), Some(4));
        assert_eq!(stepped_highlight(&rows, Some(2), true), Some(3));
        assert_eq!(stepped_highlight(&rows, Some(99), true), Some(1));
        assert_eq!(stepped_highlight(&rows, Some(99), false), Some(4));
        let separators = [MenuRow::Separator, MenuRow::Separator];
        assert_eq!(first_item_row(&separators), None);
        assert_eq!(stepped_highlight(&separators, None, true), None);
    }
}
