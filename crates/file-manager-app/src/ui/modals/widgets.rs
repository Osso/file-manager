//! Shared settings row labels, choice pills and drag handles.

use super::*;

pub(super) fn section_heading(text: &'static str, p: Palette) -> impl IntoElement {
    div()
        .text_size(px(13.))
        .font_semibold()
        .text_color(solid(p.text_muted))
        .child(text)
}

pub(super) fn setting_label(
    title: &'static str,
    subtitle: &'static str,
    p: Palette,
) -> impl IntoElement {
    setting_label_shared(title, subtitle.into(), p)
}

pub(super) fn setting_label_shared(
    title: &'static str,
    subtitle: SharedString,
    p: Palette,
) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child(title),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(solid(p.text_muted))
                .child(subtitle),
        )
}

/// Minimalist 6-dot drag handle grip rendered inside drag-reorderable Settings rows.
pub(super) fn drag_grip_handle(p: Palette) -> impl IntoElement {
    let dot = || {
        div()
            .w(px(2.5))
            .h(px(2.5))
            .rounded(px(999.))
            .bg(solid(p.text_muted))
    };
    h_flex()
        .flex_shrink_0()
        .gap(px(2.5))
        .px_0p5()
        .items_center()
        .child(v_flex().gap(px(2.5)).child(dot()).child(dot()).child(dot()))
        .child(v_flex().gap(px(2.5)).child(dot()).child(dot()).child(dot()))
}

/// One choice of a settings row. A button, so Tab reaches it and Enter or Space picks it.
pub(super) fn choice_pill(
    id: impl Into<gpui_kit::ElementId>,
    label: &'static str,
    active: bool,
    p: Palette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let ring = cx.theme().ring;
    gpui_kit::base::Button::new(id)
        .px_2p5()
        .py_1()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(if active {
            soft_tint(p.accent_primary, 0.16)
        } else {
            solid(p.bg_surface)
        })
        .border_1()
        .border_color(if active {
            solid(p.accent_primary)
        } else {
            solid(p.border_subtle)
        })
        .text_xs()
        // Button sets a line height of 1; keep the text default, as the other rows have.
        .line_height(gpui_kit::phi())
        .font_medium()
        .text_color(if active {
            solid(p.accent_primary)
        } else {
            solid(p.text_secondary)
        })
        .hover(move |s| {
            if active {
                s
            } else {
                s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary))
            }
        })
        .focus_visible(move |s| s.border_color(ring))
        .on_click(on_click)
        .child(label)
}

/// A clickable row of a picker list (Favorites, Open With): tinted when `highlighted`, tinted on
/// hover otherwise. The caller sets the height and the gap.
pub(super) fn picker_row(
    id: impl Into<gpui_kit::ElementId>,
    highlighted: bool,
    p: Palette,
    cx: &gpui_kit::App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    h_flex()
        .id(id)
        .w_full()
        .flex_shrink_0()
        .px_2p5()
        .items_center()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .when(highlighted, |el| {
            el.bg(soft_tint(
                p.accent_primary,
                if p.is_dark { 0.16 } else { 0.12 },
            ))
        })
        .when(!highlighted, |el| {
            el.hover(move |s| s.bg(solid(p.bg_hover)))
        })
}
