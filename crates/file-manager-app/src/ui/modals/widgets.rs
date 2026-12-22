//! Shared settings row labels, switches, picker rows and drag handles.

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

/// An on/off switch for a settings row.
pub(super) fn setting_switch(
    id: impl Into<gpui_kit::ElementId>,
    checked: bool,
    label: impl Into<SharedString>,
    on_change: impl Fn(&mut Workspace, bool, &mut Window, &mut Context<Workspace>) + 'static,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let view = cx.entity();
    gpui_widgets::Switch::new(id)
        .checked(checked)
        .accessibility_label(label)
        .on_change(move |on, _, window, cx| {
            view.update(cx, |this, cx| on_change(this, on, window, cx));
        })
}

/// A clickable row of a picker list (Favorites, Open With), highlighted when selected. The
/// caller sets the height and the gap.
pub(super) fn picker_row(
    id: impl Into<gpui_kit::ElementId>,
    highlighted: bool,
    cx: &gpui_kit::App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    gpui_widgets::list_row(id, &gpui_widgets::Palette::of(cx), highlighted)
        .w_full()
        .flex_shrink_0()
        .px_2p5()
        .cursor_pointer()
}
