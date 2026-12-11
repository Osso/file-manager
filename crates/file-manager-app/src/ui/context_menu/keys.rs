//! Keyboard highlight for an open context menu.
//!
//! Pure stepping over the row list, plus the workspace entry points that apply it.
//! The menu is flat (no submenus), so Left/Right do nothing; every key is swallowed
//! while the menu is open so nothing reaches the file list behind it.

use super::*;

/// The first actionable row, or `None` when the menu has no actionable row.
pub(super) fn first_actionable_row(rows: &[MenuRow]) -> Option<usize> {
    rows.iter().position(MenuRow::is_actionable)
}

/// One step from `current` in `delta` direction (+1 down, -1 up), skipping rows that are
/// not actionable and wrapping at both ends. `current` may be stale or not actionable
/// (rows are rebuilt every frame): the step then lands on the first actionable row in
/// that direction from it. Returns `None` only when no row is actionable.
pub(super) fn stepped_highlight(
    rows: &[MenuRow],
    current: Option<usize>,
    delta: isize,
) -> Option<usize> {
    let actionable: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.is_actionable())
        .map(|(index, _)| index)
        .collect();
    let first = *actionable.first()?;
    let last = *actionable.last()?;
    let Some(current) = current else {
        return Some(if delta < 0 { last } else { first });
    };
    if delta > 0 {
        return actionable
            .iter()
            .copied()
            .find(|&index| index > current)
            .or(Some(first));
    }
    if delta < 0 {
        return actionable
            .iter()
            .rev()
            .copied()
            .find(|&index| index < current)
            .or(Some(last));
    }
    Some(current).filter(|index| rows.get(*index).is_some_and(MenuRow::is_actionable))
}

impl Workspace {
    /// The rows of the open menu, rebuilt exactly as the render builds them.
    fn open_menu_rows(&self) -> Option<Vec<MenuRow>> {
        let menu = self.context_menu.as_ref()?;
        Some(build_rows(self, &menu.target))
    }

    /// Highlights `row_idx` when it is actionable; hover and arrow keys share this state,
    /// so the two never show two highlighted rows.
    pub(crate) fn set_menu_highlight(&mut self, row_idx: usize, cx: &mut Context<Self>) {
        let is_actionable = self
            .open_menu_rows()
            .and_then(|rows| rows.get(row_idx).map(MenuRow::is_actionable))
            .unwrap_or(false);
        if !is_actionable {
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
            "down" => stepped_highlight(&rows, current, 1),
            "up" => stepped_highlight(&rows, current, -1),
            "home" => first_actionable_row(&rows),
            "end" => stepped_highlight(&rows, None, -1),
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
    /// A missing or non-actionable highlight (rows changed since it was set) runs nothing.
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
                MenuRow::Item {
                    action,
                    enabled: true,
                    ..
                } => Some(action.clone()),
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

    fn item(id: &'static str, enabled: bool) -> MenuRow {
        let row = MenuRow::item(
            id,
            id,
            LucideIcon::Copy,
            MenuAction::Clipboard(ClipboardAction::CopySelected),
        );
        if enabled { row } else { row.disabled() }
    }

    /// [item, separator, disabled item, item, separator, item] — indexes 0, 3, 5 actionable.
    fn fixture() -> Vec<MenuRow> {
        vec![
            item("a", true),
            MenuRow::Separator,
            item("b", false),
            item("c", true),
            MenuRow::Separator,
            item("d", true),
        ]
    }

    #[test]
    fn first_actionable_row_skips_leading_separator_and_disabled() {
        assert_eq!(first_actionable_row(&fixture()), Some(0));
        let leading = vec![MenuRow::Separator, item("off", false), item("on", true)];
        assert_eq!(first_actionable_row(&leading), Some(2));
        assert_eq!(first_actionable_row(&[]), None);
        let none_actionable = vec![MenuRow::Separator, item("off", false)];
        assert_eq!(first_actionable_row(&none_actionable), None);
    }

    #[test]
    fn stepped_highlight_skips_separators_and_disabled_rows() {
        let rows = fixture();
        assert_eq!(stepped_highlight(&rows, Some(0), 1), Some(3));
        assert_eq!(stepped_highlight(&rows, Some(3), 1), Some(5));
        assert_eq!(stepped_highlight(&rows, Some(5), -1), Some(3));
        assert_eq!(stepped_highlight(&rows, Some(3), -1), Some(0));
    }

    #[test]
    fn stepped_highlight_wraps_at_both_ends() {
        let rows = fixture();
        assert_eq!(stepped_highlight(&rows, Some(5), 1), Some(0));
        assert_eq!(stepped_highlight(&rows, Some(0), -1), Some(5));
    }

    #[test]
    fn stepped_highlight_from_none_and_from_stale_rows() {
        let rows = fixture();
        assert_eq!(stepped_highlight(&rows, None, 1), Some(0));
        assert_eq!(stepped_highlight(&rows, None, -1), Some(5));
        // Current on a separator or a disabled row: step to the next actionable row.
        assert_eq!(stepped_highlight(&rows, Some(1), 1), Some(3));
        assert_eq!(stepped_highlight(&rows, Some(2), 1), Some(3));
        assert_eq!(stepped_highlight(&rows, Some(4), -1), Some(3));
        // Current past the end: down wraps to the first, up lands on the last.
        assert_eq!(stepped_highlight(&rows, Some(99), 1), Some(0));
        assert_eq!(stepped_highlight(&rows, Some(99), -1), Some(5));
    }

    #[test]
    fn stepped_highlight_without_actionable_rows_is_none() {
        let rows = vec![MenuRow::Separator, item("off", false)];
        assert_eq!(stepped_highlight(&rows, Some(0), 1), None);
        assert_eq!(stepped_highlight(&rows, None, 1), None);
        assert_eq!(stepped_highlight(&[], None, -1), None);
    }

    #[test]
    fn stepped_highlight_with_zero_delta_keeps_only_actionable_current() {
        let rows = fixture();
        assert_eq!(stepped_highlight(&rows, Some(3), 0), Some(3));
        assert_eq!(stepped_highlight(&rows, Some(1), 0), None);
        assert_eq!(stepped_highlight(&rows, None, 0), Some(0));
    }
}
