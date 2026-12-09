//! Floating context menu layout and row rendering.

use super::*;
use gpui_kit::component::ActiveTheme as _;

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

    const MENU_W: f32 = 286.0;
    const ITEM_H: f32 = 31.0;
    const SEP_H: f32 = 9.0;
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

    div()
        .id("ctx-menu-overlay")
        .absolute()
        .inset_0()
        .occlude()
        .child(
            div()
                .id("ctx-menu-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_scroll(|_, _, cx| {
                    cx.stop_propagation();
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.dismiss_context_menu(cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.dismiss_context_menu(cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.dismiss_context_menu(cx);
                    }),
                ),
        )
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
                    match row {
                        MenuRow::Separator => div()
                            .w_full()
                            .h(px(1.))
                            .my_1()
                            .bg(solid(p.border_subtle))
                            .into_any_element(),
                        MenuRow::Item {
                            id,
                            label,
                            shortcut,
                            icon,
                            danger,
                            action,
                        } => {
                            let text_hex = if danger {
                                p.status_error
                            } else {
                                p.text_primary
                            };
                            let icon_hex = if danger {
                                p.status_error
                            } else {
                                p.text_secondary
                            };
                            let icon_el = match icon {
                                MenuIcon::Lucide(i) => {
                                    Icon::new(i).xsmall().text_color(solid(icon_hex))
                                }
                                MenuIcon::Kit(i) => {
                                    Icon::new(i).xsmall().text_color(solid(icon_hex))
                                }
                            };

                            h_flex()
                                .id((id, row_idx))
                                .w_full()
                                .h(px(ITEM_H))
                                .px_2()
                                .gap_2()
                                .items_center()
                                .justify_between()
                                .rounded(cx.theme().radius)
                                .cursor_pointer()
                                .hover(move |s| {
                                    if danger {
                                        s.bg(soft_tint(p.status_error, 0.14))
                                    } else {
                                        s.bg(solid(p.bg_hover))
                                    }
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                        this.dismiss_context_menu(cx);
                                        execute_action(this, action.clone(), window, cx);
                                    }),
                                )
                                .child(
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
                                        ),
                                )
                                .when_some(shortcut, |el, sc| {
                                    el.child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(12.))
                                            .text_color(solid(p.text_muted))
                                            .child(sc),
                                    )
                                })
                                .into_any_element()
                        }
                    }
                })),
        )
        .into_any_element()
}
