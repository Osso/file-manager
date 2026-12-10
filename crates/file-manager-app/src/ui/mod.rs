pub mod bulk_rename;
pub mod command_palette;
pub mod context_menu;
pub mod disk_analyzer;
pub mod global_search;
pub mod header;
pub mod inline_preview;
pub mod modals;
pub mod pane;
pub mod quicklook;
pub mod sidebar;
pub mod transfers;
pub mod views;
pub mod workspace;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{Div, ParentElement as _, ScrollHandle, Stateful, Styled as _, div};

/// The scroll area `area`, which tracks `scroll`, in a wrapper that draws its vertical
/// scrollbar. On the scrolled element itself the bar moves with the content and leaves the
/// view. Size the wrapper as the area would be sized; the area fills it.
pub(crate) fn scroll_pane(area: Stateful<Div>, scroll: &ScrollHandle) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .child(area.size_full())
        .vertical_scrollbar(scroll)
}

/// The item `delta` places from `current` in `all`, wrapping around.
pub fn step_wrapping<T: Copy + PartialEq>(all: &[T], current: T, delta: isize) -> T {
    let index = all
        .iter()
        .position(|c| *c == current)
        .expect("current is in all");
    let next = (index as isize + delta).rem_euclid(all.len() as isize);
    all[next as usize]
}

/// Rows PageUp / PageDown move in keyboard lists.
pub const PAGE_STEP: usize = 15;

/// The list row ↑ / ↓ / Home / End / PageUp / PageDown moves to from `current` in a list of `len` rows, or `None`
/// for an empty list or another key. With no current row every key lands on the first row.
pub fn stepped_row(current: Option<usize>, len: usize, key: &str) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let Some(current) = current else {
        return matches!(key, "up" | "down" | "home" | "end" | "pageup" | "pagedown").then_some(0);
    };
    match key {
        "up" => Some(current.saturating_sub(1)),
        "down" => Some((current + 1).min(last)),
        "pageup" => Some(current.saturating_sub(PAGE_STEP)),
        "pagedown" => Some(current.saturating_add(PAGE_STEP).min(last)),
        "home" => Some(0),
        "end" => Some(last),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepped_row_moves_within_bounds() {
        assert_eq!(stepped_row(Some(0), 3, "up"), Some(0));
        assert_eq!(stepped_row(Some(1), 3, "down"), Some(2));
        assert_eq!(stepped_row(Some(2), 3, "down"), Some(2));
        assert_eq!(stepped_row(Some(1), 3, "end"), Some(2));
        assert_eq!(stepped_row(None, 3, "end"), Some(0));
        assert_eq!(stepped_row(Some(0), 0, "down"), None);
        assert_eq!(stepped_row(Some(0), 3, "x"), None);
        assert_eq!(stepped_row(Some(20), 100, "pageup"), Some(5));
        assert_eq!(stepped_row(Some(3), 100, "pageup"), Some(0));
        assert_eq!(stepped_row(Some(90), 100, "pagedown"), Some(99));
    }

    #[test]
    fn step_wrapping_wraps_both_ways() {
        assert_eq!(step_wrapping(&[1, 2, 3], 3, 1), 1);
        assert_eq!(step_wrapping(&[1, 2, 3], 1, -1), 3);
    }
}
