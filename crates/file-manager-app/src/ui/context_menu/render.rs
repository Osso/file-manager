//! Floating context menu layout and row rendering.

use super::*;
use crate::theme::Palette;
use gpui_kit::AnyElement;
use gpui_kit::component::ActiveTheme as _;

const MENU_W: f32 = 286.0;
const ITEM_H: f32 = 31.0;
const SEP_H: f32 = 9.0;

/// Renders the flat floating context menu clamped cleanly inside the viewport.
pub fn render_context_menu(
    ws: &Workspace,
    menu: &ContextMenuState,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let rows = build_rows(ws, &menu.target);
    if rows.is_empty() {
        return div().into_any_element();
    }
    let highlighted_row = menu.highlighted_row;
    let (left, top) = menu_origin(menu, &rows, window);

    div()
        .id("ctx-menu-overlay")
        .absolute()
        .inset_0()
        .occlude()
        .child(context_menu_backdrop(cx))
        .child(
            v_flex()
                .id("ctx-menu-card")
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(MENU_W))
                .p_1()
                .bg(solid(p.bg_elevated))
                .border_1()
                .border_color(solid(p.border))
                .rounded(cx.theme().radius_lg)
                .occlude()
                .children(rows.into_iter().enumerate().map(|(row_idx, row)| {
                    render_menu_row(row_idx, row, highlighted_row == Some(row_idx), p, cx)
                })),
        )
        .into_any_element()
}

/// Top-left corner of the menu: the click position, moved so the whole menu (its height
/// estimated from `rows`) stays 8 px inside the window.
fn menu_origin(menu: &ContextMenuState, rows: &[MenuRow], window: &Window) -> (f32, f32) {
    let est_h: f32 = 10.0
        + rows
            .iter()
            .map(|r| match r {
                MenuRow::Separator => SEP_H,
                MenuRow::Item { .. } => ITEM_H,
            })
            .sum::<f32>();
    let vp = window.viewport_size();
    let max_x = (f32::from(vp.width) - MENU_W - 8.0).max(8.0);
    let max_y = (f32::from(vp.height) - est_h - 8.0).max(8.0);
    let left = f32::from(menu.position.x).clamp(8.0, max_x);
    let top = f32::from(menu.position.y).clamp(8.0, max_y);
    (left, top)
}

/// Covers the window under the menu: any mouse button closes the menu, and scrolling stops here.
fn context_menu_backdrop(cx: &mut Context<Workspace>) -> impl IntoElement {
    [MouseButton::Left, MouseButton::Right, MouseButton::Middle]
        .into_iter()
        .fold(
            div()
                .id("ctx-menu-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation()),
            |el, button| {
                el.on_mouse_down(
                    button,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.dismiss_context_menu(cx);
                    }),
                )
            },
        )
}

/// A separator line, or a clickable item: icon, label and optional shortcut (danger items red).
/// The keyboard/hover highlight tints the row like hover does, so the two share one row.
fn render_menu_row(
    row_idx: usize,
    row: MenuRow,
    highlighted: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let MenuRow::Item {
        id,
        label,
        shortcut,
        icon,
        danger,
        enabled,
        action,
    } = row
    else {
        return div()
            .w_full()
            .h(px(1.))
            .my_1()
            .bg(solid(p.border_subtle))
            .into_any_element();
    };
    menu_item_frame((id, row_idx), danger, enabled, highlighted, p, cx)
        .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
            this.set_menu_highlight(row_idx, cx);
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                if enabled {
                    this.dismiss_context_menu(cx);
                    execute_action(this, action.clone(), window, cx);
                }
            }),
        )
        .child(menu_item_label(icon, label, danger, enabled, p))
        .when_some(shortcut, |el, sc| el.child(menu_item_shortcut(sc, p)))
        .into_any_element()
}

/// A menu item row without content. The shared highlight tints it (red for a `danger` item);
/// hover does the same, so mouse and keys never show two highlighted rows.
fn menu_item_frame(
    id: impl Into<gpui_kit::ElementId>,
    danger: bool,
    enabled: bool,
    highlighted: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let highlight_bg = if danger {
        soft_tint(p.status_error, 0.14)
    } else {
        solid(p.bg_hover)
    };
    h_flex()
        .id(id)
        .w_full()
        .h(px(ITEM_H))
        .px_2()
        .gap_2()
        .items_center()
        .justify_between()
        .rounded(cx.theme().radius)
        .map(|el| if enabled { el.cursor_pointer() } else { el })
        .when(highlighted && enabled, |el| el.bg(highlight_bg))
        .hover(move |s| if enabled { s.bg(highlight_bg) } else { s })
}

/// The item's shortcut, right-aligned and muted.
fn menu_item_shortcut(shortcut: &'static str, p: Palette) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .text_size(px(12.))
        .text_color(solid(p.text_muted))
        .child(shortcut)
}

/// Icon and label of a menu item; red for a destructive item, muted when disabled.
fn menu_item_label(
    icon: MenuIcon,
    label: SharedString,
    danger: bool,
    enabled: bool,
    p: Palette,
) -> impl IntoElement {
    let (text_hex, icon_hex) = if !enabled {
        (p.text_muted, p.text_muted)
    } else if danger {
        (p.status_error, p.status_error)
    } else {
        (p.text_primary, p.text_secondary)
    };
    let icon_el = match icon {
        MenuIcon::Lucide(i) => Icon::new(i).xsmall().text_color(solid(icon_hex)),
        MenuIcon::Kit(i) => Icon::new(i).xsmall().text_color(solid(icon_hex)),
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(icon_el)
        .child(
            div()
                .truncate()
                .text_xs()
                .text_color(solid(text_hex))
                .child(label),
        )
}
