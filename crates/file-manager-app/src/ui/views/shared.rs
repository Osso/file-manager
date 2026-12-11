//! Common entry icons, marquee overlay and empty states.

use super::*;

pub struct RowIconAppearance {
    pub fallback_icon: LucideIcon,
    pub icon_hex: u32,
    pub px_size: f32,
    pub small: bool,
    pub is_hidden: bool,
    pub is_cut: bool,
}

pub fn render_row_entry_icon(
    sys_icon: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    appearance: RowIconAppearance,
    p: Palette,
) -> gpui_kit::AnyElement {
    let RowIconAppearance {
        fallback_icon,
        icon_hex,
        px_size,
        small,
        is_hidden,
        is_cut,
    } = appearance;
    if let Some(render_img) = sys_icon {
        return render_system_row_icon(render_img, px_size, is_hidden, is_cut).into_any_element();
    }
    let icon = Icon::new(fallback_icon);
    let sized = if small { icon.small() } else { icon.xsmall() };
    let color = if is_hidden || is_cut {
        p.text_muted
    } else {
        icon_hex
    };
    sized.text_color(solid(color)).into_any_element()
}

/// A theme icon `px_size` square, faded for a cut item and less for a hidden one.
fn render_system_row_icon(
    render_img: std::sync::Arc<gpui_kit::RenderImage>,
    px_size: f32,
    is_hidden: bool,
    is_cut: bool,
) -> impl IntoElement {
    const CUT_ICON_OPACITY: f32 = 0.45;
    const HIDDEN_ICON_OPACITY: f32 = 0.65;
    let opacity = if is_cut {
        CUT_ICON_OPACITY
    } else if is_hidden {
        HIDDEN_ICON_OPACITY
    } else {
        1.0
    };
    div()
        .w(px(px_size))
        .h(px(px_size))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .opacity(opacity)
        .child(
            img(render_img)
                .w(px(px_size))
                .h(px(px_size))
                .object_fit(ObjectFit::Contain),
        )
}

pub(super) fn render_marquee_overlay(
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    p: Palette,
) -> impl IntoElement {
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(width))
        .h(px(height))
        .bg(soft_tint(p.accent_primary, 0.16))
        .border_1()
        .border_color(solid(p.accent_primary))
        .rounded(px(2.))
}

pub(super) fn render_empty_state(
    loading: bool,
    error: Option<String>,
    filtered: bool,
    p: Palette,
) -> impl IntoElement {
    let (headline, helper): (SharedString, SharedString) = if loading {
        (
            "Loading folder".into(),
            "Reading directory entries...".into(),
        )
    } else if let Some(err) = error {
        ("Unable to open folder".into(), err.into())
    } else if filtered {
        (
            "No matching items".into(),
            "Clear the filter box to see all items in this folder.".into(),
        )
    } else {
        (
            "This folder is empty".into(),
            "Create a new folder with Ctrl+Shift+N or drop items here.".into(),
        )
    };

    v_flex()
        .flex_1()
        .size_full()
        .items_center()
        .justify_center()
        .gap_1()
        .px_6()
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child(headline),
        )
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child(helper),
        )
}

/// A "TYPE (N)" group divider row in grouped Details and Compact lists, `row_h` high.
pub(in crate::ui) fn render_group_header(
    ws: &Workspace,
    label: &str,
    count: usize,
    row_h: f32,
) -> gpui_kit::AnyElement {
    let p = ws.palette();
    let header_text: SharedString = format!("{} ({count})", label.to_uppercase()).into();
    h_flex()
        .w_full()
        .h(px(row_h))
        .px_3()
        .gap_2()
        .items_center()
        .bg(p.row_outer_bg())
        .child(
            div()
                .flex_shrink_0()
                .text_size(ws.ui_px(11.))
                .font_semibold()
                .text_color(solid(p.accent_primary))
                .child(header_text),
        )
        .child(div().flex_1().h(px(1.)).bg(p.border_cut()))
        .into_any_element()
}

/// The background of a list view: a drop target for the folder shown, with the folder's
/// context menu on a right click that no row took.
pub(super) fn pane_canvas(
    model: &file_manager_core::PaneModel,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Div {
    let pane_dir = model
        .location
        .as_local_path()
        .map(|path| path.to_path_buf());
    v_flex()
        .size_full()
        .bg(p.canvas_bg())
        .overflow_hidden()
        .when_some(pane_dir, |el, dir| {
            folder_drop_target(
                el,
                dir,
                move |style| style.border_1().border_color(solid(p.accent_primary)),
                cx,
            )
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                if !window.default_prevented() {
                    this.open_pane_bg_context_menu(ev, cx);
                }
            }),
        )
}
