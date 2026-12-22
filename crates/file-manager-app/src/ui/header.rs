use file_manager_core::Location;
use gpui_kit::{
    Context, Decorations, Div, Hsla, InteractiveElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, SharedString, Stateful, StatefulInteractiveElement, Window, WindowControlArea,
    assets::IconName as LucideIcon,
    component::{IconName, StyledExt as _, h_flex},
    div,
    prelude::*,
    px,
};

use crate::shortcuts::with_hint;
use crate::theme::{Palette, path_tooltip, soft_tint, solid};
use crate::ui::pane::{chrome_icon, icon_button};
use crate::ui::views::folder_drop_target;
use crate::ui::workspace::{TabUiState, Workspace};

/// Renders the integrated frameless title bar: sidebar toggle, scrollable tabs,
/// a `WindowControlArea::Drag` spacer and the settings button. No minimize/maximize/close
/// buttons: the window manager (niri) handles those.
pub fn render_header(
    ws: &Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();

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
        .child(render_sidebar_toggle(ws, cx))
        .child(render_tab_strip(ws, cx))
        .child(render_new_tab_button(ws, cx))
        // Flexible draggable empty titlebar spacer
        .child(attach_titlebar_drag(
            div()
                .id("hdr-titlebar-drag")
                .flex_1()
                .min_w(ws.ui_px(36.))
                .h_full(),
            client_decorated(window),
            cx,
        ))
        .child(render_settings_button(ws, cx))
}

/// Whether the app draws its own window decorations, so the title bar handles its drag.
fn client_decorated(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

fn render_sidebar_toggle(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    icon_button(
        ws,
        "hdr-toggle-sidebar",
        IconName::PanelLeft,
        with_hint("Toggle Sidebar", "toggle_sidebar"),
        true,
        |this, _, cx| this.toggle_sidebar(cx),
        cx,
    )
}

/// The scrollable strip of tabs.
fn render_tab_strip(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    let active_tab = ws.active_tab_index;
    h_flex()
        .id("header-tab-strip")
        .flex_initial()
        .min_w_0()
        .h_full()
        .items_center()
        .gap(ws.ui_px(4.))
        .overflow_x_scroll()
        .track_scroll(&ws.tab_scroll)
        .children(
            ws.tabs
                .iter()
                .enumerate()
                .map(|(idx, tab)| render_tab(ws, idx, tab, idx == active_tab, cx)),
        )
}

fn render_new_tab_button(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    icon_button(
        ws,
        "hdr-new-tab",
        LucideIcon::Plus,
        with_hint("New Tab", "new_tab"),
        true,
        |this, window, cx| this.open_new_tab(Location::home(), window, cx),
        cx,
    )
}

/// The settings button at the right end, outside the drag area.
fn render_settings_button(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    div().flex_shrink_0().pr(ws.ui_px(8.)).child(icon_button(
        ws,
        "hdr-open-settings",
        IconName::Settings,
        with_hint("Settings", "settings"),
        true,
        |this, _, cx| this.open_settings_modal(cx),
        cx,
    ))
}

/// One tab in the title-bar strip: icon, title and close button. Left click selects, middle
/// click closes. A tab showing a local folder accepts dropped files into that folder.
fn render_tab(
    ws: &Workspace,
    idx: usize,
    tab: &TabUiState,
    is_active: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let (_, _, icon_hex, title_hex) = tab_colors(is_active, ws.palette());
    let tab_full_path: SharedString = tab.model.pane.location.display_path().into();
    let dest = tab
        .model
        .pane
        .location
        .as_local_path()
        .map(|p| p.to_path_buf());
    let accent = ws.palette().accent_primary;
    let el = tab_shell(ws, idx, is_active, tab_full_path.clone())
        .tooltip(move |window, cx| path_tooltip(tab_full_path.clone(), window, cx));
    let el = match dest {
        Some(dest) if dest.is_dir() => {
            folder_drop_target(el, dest, move |style| style.bg(soft_tint(accent, 0.22)), cx)
        }
        _ => el,
    };
    el.on_mouse_down(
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
    .child(chrome_icon(ws, tab_icon(&tab.model.pane.location), 12.).text_color(solid(icon_hex)))
    .child(tab_title(tab.model.title().into(), title_hex))
    .child(render_tab_close_button(ws, idx, cx))
}

/// The rounded box of a tab, highlighted when active or hovered.
fn tab_shell(ws: &Workspace, idx: usize, is_active: bool, path: SharedString) -> Stateful<Div> {
    let p = ws.palette();
    let (bg, border, _, _) = tab_colors(is_active, p);
    h_flex()
        .id((path, idx))
        .h(ws.ui_px(30.))
        .max_w(ws.ui_px(210.))
        .min_w(ws.ui_px(104.))
        .px(ws.ui_px(8.))
        .gap(ws.ui_px(4.))
        .items_center()
        .rounded(ws.radius())
        .cursor_pointer()
        .bg(bg)
        .border_1()
        .border_color(border)
        .hover(move |s| if is_active { s } else { s.bg(p.hover_bg()) })
}

/// Background, border, icon and title colours of the active or another tab.
fn tab_colors(is_active: bool, p: Palette) -> (Hsla, Hsla, u32, u32) {
    if is_active {
        (
            p.input_bg(),
            p.border_cut(),
            p.accent_primary,
            p.text_primary,
        )
    } else {
        let clear = gpui_kit::transparent_black();
        (clear, clear, p.text_muted, p.text_secondary)
    }
}

fn tab_title(title: SharedString, color_hex: u32) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_xs()
        .font_medium()
        .text_color(solid(color_hex))
        .child(crate::ui::single_line_name(title))
}

/// The × of a tab; a click closes that tab only.
fn render_tab_close_button(
    ws: &Workspace,
    idx: usize,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let p = ws.palette();
    div()
        .id(("tab-close", idx))
        .w(ws.ui_px(16.))
        .h(ws.ui_px(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .text_color(solid(p.text_muted))
        .hover(move |s| s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary)))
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
        .child(chrome_icon(ws, LucideIcon::X, 12.))
}

fn tab_icon(location: &Location) -> LucideIcon {
    match location {
        Location::Archive { .. } => LucideIcon::FileArchive,
        Location::Search { .. } => LucideIcon::Search,
        Location::DiskAnalyzer => LucideIcon::HardDrive,
        Location::Trash => LucideIcon::Trash,
        _ => LucideIcon::Folder,
    }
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
    .on_mouse_up(MouseButton::Left, cx.listener(disarm_titlebar_drag))
    .on_mouse_up_out(MouseButton::Left, cx.listener(disarm_titlebar_drag))
    .on_mouse_move(cx.listener(move_window_on_titlebar_drag))
}

fn disarm_titlebar_drag<E>(ws: &mut Workspace, _: &E, _: &mut Window, _: &mut Context<Workspace>) {
    ws.titlebar_drag_armed = false;
}

/// A move with the left button held after a press on the title bar starts the window move.
fn move_window_on_titlebar_drag(
    ws: &mut Workspace,
    event: &MouseMoveEvent,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    if event.pressed_button != Some(MouseButton::Left) {
        ws.titlebar_drag_armed = false;
        return;
    }
    if ws.titlebar_drag_armed {
        ws.titlebar_drag_armed = false;
        cx.stop_active_drag(window);
        window.start_window_move();
    }
}
