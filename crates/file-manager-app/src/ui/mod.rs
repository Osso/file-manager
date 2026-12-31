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
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AccessibleAction, AppContext as _, Context, Div, ElementId, EmptyView, MouseButton,
    MouseDownEvent, MouseUpEvent, ParentElement as _, Pixels, Role, ScrollHandle, SharedString,
    Stateful, StatefulInteractiveElement, Styled as _, StyledText, Window, div, prelude::*, px,
};
use std::rc::Rc;

use workspace::Workspace;

/// Runs `on_press` when the left mouse button goes down on `el`, and when an accessibility
/// client (screen reader, agent) clicks it by its `role` and `label`. The latter arrives as a
/// complete double click: a file or analyzer row is selected by the first and opened by the
/// second. It does nothing while an overlay covers `el`, where the mouse does not reach it.
pub(crate) fn pressable<E: StatefulInteractiveElement>(
    el: E,
    role: Role,
    label: impl Into<SharedString>,
    cx: &Context<Workspace>,
    on_press: impl Fn(&mut Workspace, &MouseDownEvent, &mut Window, &mut Context<Workspace>) + 'static,
) -> E {
    pressable_when(|ws| !ws.overlay_open(), el, role, label, cx, on_press)
}

/// [`pressable`] for a row of an overlay (menu, palette, search).
pub(crate) fn overlay_pressable<E: StatefulInteractiveElement>(
    el: E,
    role: Role,
    label: impl Into<SharedString>,
    cx: &Context<Workspace>,
    on_press: impl Fn(&mut Workspace, &MouseDownEvent, &mut Window, &mut Context<Workspace>) + 'static,
) -> E {
    pressable_when(|_| true, el, role, label, cx, on_press)
}

fn pressable_when<E: StatefulInteractiveElement>(
    reachable: fn(&Workspace) -> bool,
    el: E,
    role: Role,
    label: impl Into<SharedString>,
    cx: &Context<Workspace>,
    on_press: impl Fn(&mut Workspace, &MouseDownEvent, &mut Window, &mut Context<Workspace>) + 'static,
) -> E {
    let on_press = Rc::new(on_press);
    let on_accessible_press = on_press.clone();
    let accessible_click = cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
        if reachable(this) {
            on_accessible_press(this, ev, window, cx);
            this.handle_mouse_up(&MouseUpEvent::default(), window, cx);
        }
    });
    el.role(role)
        .aria_label(label)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                on_press(this, ev, window, cx);
            }),
        )
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            let click = MouseDownEvent {
                click_count: 2,
                ..Default::default()
            };
            accessible_click(&click, window, cx);
        })
}

/// Show line breaks without allowing a file name to occupy another row.
fn single_line_name(name: SharedString) -> SharedString {
    if !name.contains(['\r', '\n']) {
        return name;
    }
    name.replace('\r', "␍").replace('\n', "␊").into()
}

/// A file name on one line, cut in the middle when it does not fit (Finder style), so its
/// start, its last letters and its extension stay visible. Hovering a cut name shows it whole.
pub(crate) fn file_name_label(name: impl Into<SharedString>) -> Stateful<Div> {
    let original = name.into();
    let name = single_line_name(original.clone());
    let text = StyledText::new(name.clone());
    let shown = text.layout().clone();
    div()
        .id(ElementId::Name(original))
        .truncate()
        .text_ellipsis_middle()
        .child(text)
        .tooltip(move |window, cx| {
            // A div tooltip cannot be declined: a name that fits gets one that draws nothing.
            if shown.text() == name.as_ref() {
                return cx.new(|_| EmptyView).into();
            }
            Tooltip::new(name.clone()).build(window, cx)
        })
}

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

/// Moves `scroll` down by `dy` (up when negative), within its content.
pub(crate) fn scroll_down_by(scroll: &ScrollHandle, dy: Pixels) {
    let lowest = -scroll.max_offset().y;
    let mut offset = scroll.offset();
    offset.y = (offset.y - dy).max(lowest).min(px(0.));
    scroll.set_offset(offset);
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
    fn file_labels_show_each_line_break_without_changing_the_name() {
        let name = SharedString::from("one\ntwo\rthree\r\n.txt");
        assert_eq!(
            single_line_name(name.clone()).as_ref(),
            "one␊two␍three␍␊.txt"
        );
        assert_eq!(name.as_ref(), "one\ntwo\rthree\r\n.txt");
        assert_eq!(single_line_name("café ␊.txt".into()).as_ref(), "café ␊.txt");
    }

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
