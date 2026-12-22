//! Floating context menu layout and row rendering.

use super::*;
use crate::theme::Palette;
use crate::ui::overlay_pressable;
use gpui_kit::base::Positioner;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{Anchor, AnyElement, Role};
use gpui_widgets::Metal as _;

const MENU_W: f32 = 286.0;
const ITEM_H: f32 = 31.0;

/// Renders the floating context menu clamped cleanly inside the viewport.
pub fn render_context_menu(
    ws: &Workspace,
    menu: &ContextMenuState,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let rows = build_rows(ws, &menu.target);
    if rows.is_empty() {
        return div().into_any_element();
    }
    let highlighted_row = menu.highlighted_row;
    let card = v_flex()
        .id("ctx-menu-card")
        .w(px(MENU_W))
        .p_1()
        .plate(&gpui_widgets::Palette::of(cx))
        .rounded(cx.theme().radius_lg)
        .occlude()
        .children(rows.into_iter().enumerate().map(|(row_idx, row)| {
            render_menu_row(row_idx, row, highlighted_row == Some(row_idx), p, cx)
        }));

    div()
        .id("ctx-menu-overlay")
        .absolute()
        .inset_0()
        .occlude()
        .child(context_menu_backdrop(cx))
        .child(
            Positioner::corner(Anchor::TopLeft, menu.position)
                .margin(px(8.))
                .child(card),
        )
        .into_any_element()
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
    menu_item_frame((id, row_idx), danger, highlighted, p, cx)
        .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
            this.set_menu_highlight(row_idx, cx);
        }))
        .map(|el| {
            overlay_pressable(
                el,
                Role::MenuItem,
                label.clone(),
                cx,
                move |this, _, window, cx| {
                    this.dismiss_context_menu(cx);
                    execute_action(this, action.clone(), window, cx);
                },
            )
        })
        .child(menu_item_label(icon, label, danger, p))
        .when_some(shortcut.and_then(|key| key.text(cx)), |el, sc| {
            el.child(gpui_widgets::kbd(&gpui_widgets::Palette::of(cx), &sc))
        })
        .into_any_element()
}

/// A menu item row without content. The shared highlight tints it (red for a `danger` item);
/// hover does the same, so mouse and keys never show two highlighted rows.
fn menu_item_frame(
    id: impl Into<gpui_kit::ElementId>,
    danger: bool,
    highlighted: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let highlight_bg = if danger {
        soft_tint(p.status_error, 0.14)
    } else {
        gpui_widgets::Palette::of(cx).hover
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
        .cursor_pointer()
        .when(highlighted, |el| el.bg(highlight_bg))
        .hover(move |s| s.bg(highlight_bg))
}

/// Icon and label of a menu item; red for a `danger` item.
fn menu_item_label(
    icon: MenuIcon,
    label: SharedString,
    danger: bool,
    p: Palette,
) -> impl IntoElement {
    let (text_hex, icon_hex) = if danger {
        (p.status_error, p.status_error)
    } else {
        (p.text_primary, p.text_secondary)
    };
    let icon_el = match icon {
        MenuIcon::Lucide(i) => Icon::new(i).xsmall().text_color(solid(icon_hex)),
        MenuIcon::Kit(i) => Icon::new(i).xsmall().text_color(solid(icon_hex)),
        MenuIcon::Check(true) => Icon::new(LucideIcon::Check)
            .xsmall()
            .text_color(solid(p.accent_primary)),
        MenuIcon::Check(false) => Icon::empty().xsmall(),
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
