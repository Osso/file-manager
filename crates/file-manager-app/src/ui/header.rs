use file_manager_core::Location;
use gpui_kit::{
    Context, Decorations, InteractiveElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    SharedString, StatefulInteractiveElement, Window, WindowControlArea,
    assets::IconName as LucideIcon,
    component::{IconName, StyledExt as _, h_flex},
    div,
    prelude::*,
    px,
};

use crate::theme::{path_tooltip, solid};
use crate::ui::pane::{chrome_icon, icon_button};
use crate::ui::workspace::Workspace;

/// Renders the integrated frameless title bar: sidebar toggle, optional scrollable tabs,
/// a `WindowControlArea::Drag` spacer and the settings button. No minimize/maximize/close
/// buttons: the window manager (niri) handles those.
pub fn render_header(
    ws: &Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let active_tab = ws.active_tab_index;
    let show_tabs = ws.settings.show_tabs;
    let client_decorated = matches!(window.window_decorations(), Decorations::Client { .. });

    h_flex()
        .id("app-header-bar")
        .w_full()
        .h(ws.ui_px(42.))
        .flex_shrink_0()
        .items_center()
        .pl(ws.ui_px(8.))
        .gap(ws.ui_px(8.))
        .bg(p.header_bg())
        .border_b_1()
        .border_color(p.border_cut())
        // Sidebar toggle (sibling outside Drag area so clicks always register)
        .child(icon_button(
            ws,
            "hdr-toggle-sidebar",
            IconName::PanelLeft,
            "Toggle Sidebar (Ctrl+B)",
            true,
            |this, _, cx| this.toggle_sidebar(cx),
            cx,
        ))
        // Optional scrollable tab strip + new tab button
        .when(show_tabs, |el| {
            el.child(
                h_flex()
                    .id("header-tab-strip")
                    .flex_initial()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .gap(ws.ui_px(4.))
                    .overflow_x_scroll()
                    .children(ws.tabs.iter().enumerate().map(|(idx, tab)| {
                        let is_active = idx == active_tab;
                        let title: SharedString = tab.model.title().into();
                        let tab_full_path: SharedString =
                            tab.model.pane.location.display_path().into();
                        let tab_icon = match tab.model.pane.location {
                            Location::Archive { .. } => LucideIcon::FileArchive,
                            Location::Search { .. } => LucideIcon::Search,
                            Location::DiskAnalyzer => LucideIcon::HardDrive,
                            Location::Trash => LucideIcon::Trash,
                            _ => LucideIcon::Folder,
                        };

                        h_flex()
                            .id(("tab-item", idx))
                            .h(ws.ui_px(30.))
                            .max_w(ws.ui_px(210.))
                            .min_w(ws.ui_px(104.))
                            .px(ws.ui_px(8.))
                            .gap(ws.ui_px(4.))
                            .items_center()
                            .rounded(ws.radius())
                            .cursor_pointer()
                            .tooltip(move |window, cx| {
                                path_tooltip(tab_full_path.clone(), window, cx)
                            })
                            .bg(if is_active {
                                p.input_bg()
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .border_1()
                            .border_color(if is_active {
                                p.border_cut()
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .hover(move |s| if is_active { s } else { s.bg(p.hover_bg()) })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    this.select_tab(idx, window, cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Middle,
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    this.close_tab_at(idx, window, cx);
                                }),
                            )
                            .child(chrome_icon(ws, tab_icon, 12.).text_color(if is_active {
                                solid(p.accent_primary)
                            } else {
                                solid(p.text_muted)
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(if is_active {
                                        solid(p.text_primary)
                                    } else {
                                        solid(p.text_secondary)
                                    })
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id(("tab-close", idx))
                                    .w(ws.ui_px(16.))
                                    .h(ws.ui_px(16.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(3.))
                                    .text_color(solid(p.text_muted))
                                    .hover(move |s| {
                                        s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary))
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                            // The tab under it would select `idx`, which after
                                            // the close is a different tab.
                                            cx.stop_propagation();
                                            window.prevent_default();
                                            this.close_tab_at(idx, window, cx);
                                        }),
                                    )
                                    .child(chrome_icon(ws, LucideIcon::X, 12.)),
                            )
                    })),
            )
            .child(icon_button(
                ws,
                "hdr-new-tab",
                LucideIcon::Plus,
                "New Tab (Ctrl+T)",
                true,
                |this, window, cx| this.open_new_tab(Location::home(), window, cx),
                cx,
            ))
        })
        // Flexible draggable empty titlebar spacer
        .child(attach_titlebar_drag(
            div()
                .id("hdr-titlebar-drag")
                .flex_1()
                .min_w(ws.ui_px(36.))
                .h_full(),
            client_decorated,
            cx,
        ))
        // Right utility controls (outside Drag area)
        .child(div().flex_shrink_0().pr(ws.ui_px(8.)).child(icon_button(
            ws,
            "hdr-open-settings",
            IconName::Settings,
            "Settings (Ctrl+,)",
            true,
            |this, _, cx| this.open_settings_modal(cx),
            cx,
        )))
}

fn attach_titlebar_drag<E>(el: E, client_decorated: bool, cx: &mut Context<Workspace>) -> E
where
    E: InteractiveElement + StatefulInteractiveElement,
{
    let el = el.window_control_area(WindowControlArea::Drag);
    if !client_decorated {
        return el;
    }
    el.on_mouse_down(
        MouseButton::Left,
        cx.listener(|this, event: &MouseDownEvent, window, _| {
            if event.click_count >= 2 {
                this.titlebar_drag_armed = false;
                window.zoom_window();
            } else {
                this.titlebar_drag_armed = true;
            }
        }),
    )
    .on_mouse_up(
        MouseButton::Left,
        cx.listener(|this, _, _, _| {
            this.titlebar_drag_armed = false;
        }),
    )
    .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(|this, _, _, _| {
            this.titlebar_drag_armed = false;
        }),
    )
    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
        if event.pressed_button != Some(MouseButton::Left) {
            this.titlebar_drag_armed = false;
            return;
        }
        if this.titlebar_drag_armed {
            this.titlebar_drag_armed = false;
            cx.stop_active_drag(window);
            window.start_window_move();
        }
    }))
}
