//! Common entry icons, marquee overlay and empty states.

use super::*;

pub(super) struct RowIconAppearance {
    pub(super) fallback_icon: LucideIcon,
    pub(super) icon_hex: u32,
    pub(super) px_size: f32,
    pub(super) small: bool,
    pub(super) is_hidden: bool,
    pub(super) is_cut: bool,
}

pub(super) fn render_row_entry_icon(
    sys_icon: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    appearance: RowIconAppearance,
    p: Palette,
) -> gpui_kit::AnyElement {
    const CUT_ICON_OPACITY: f32 = 0.45;
    const HIDDEN_ICON_OPACITY: f32 = 0.65;
    let RowIconAppearance {
        fallback_icon,
        icon_hex,
        px_size,
        small,
        is_hidden,
        is_cut,
    } = appearance;
    if let Some(render_img) = sys_icon {
        div()
            .w(px(px_size))
            .h(px(px_size))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .opacity(if is_cut {
                CUT_ICON_OPACITY
            } else if is_hidden {
                HIDDEN_ICON_OPACITY
            } else {
                1.0
            })
            .child(
                img(render_img)
                    .w(px(px_size))
                    .h(px(px_size))
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element()
    } else {
        let icon = Icon::new(fallback_icon);
        let sized = if small { icon.small() } else { icon.xsmall() };
        sized
            .text_color(if is_hidden || is_cut {
                solid(p.text_muted)
            } else {
                solid(icon_hex)
            })
            .into_any_element()
    }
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
