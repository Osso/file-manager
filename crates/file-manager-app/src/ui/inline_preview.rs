//! Inline file preview for the Columns view preview column.

use gpui_kit::{
    ObjectFit, StyledText,
    assets::IconName as LucideIcon,
    component::{Icon, Sizable as _, v_flex},
    div, img,
    prelude::*,
    px,
};

use crate::preview::PreviewPayload;
use crate::theme::{Palette, count_noun, format_size, soft_tint, solid};
use gpui_kit::component::ActiveTheme as _;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_inline_preview(
    payload: &PreviewPayload,
    preview_gen: u64,
    sys_icon: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    fallback_icon: LucideIcon,
    fallback_hex: u32,
    unit: file_manager_core::SizeUnit,
    p: Palette,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    match payload {
        PreviewPayload::Image {
            image,
            orig_width,
            orig_height,
            frame_count,
        } => v_flex()
            .w_full()
            .items_center()
            .gap_1()
            .child(
                div()
                    .w_full()
                    .h(px(164.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .child(
                        img(image.clone())
                            .id(("insp-preview-img", preview_gen))
                            .max_w_full()
                            .max_h_full()
                            .object_fit(ObjectFit::Contain),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(solid(p.text_muted))
                    .child(if *frame_count > 1 {
                        format!("{orig_width} × {orig_height}  •  Animated")
                    } else {
                        format!("{orig_width} × {orig_height}")
                    }),
            )
            .into_any_element(),
        PreviewPayload::Pdf {
            image, page_count, ..
        } => v_flex()
            .w_full()
            .items_center()
            .gap_1()
            .child(
                div()
                    .w_full()
                    .h(px(172.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .child(
                        img(image.clone())
                            .id(("insp-preview-pdf", preview_gen))
                            .max_w_full()
                            .max_h_full()
                            .object_fit(ObjectFit::Contain),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(solid(p.text_muted))
                    .child(if *page_count == 1 {
                        "PDF Document  •  1 page".to_string()
                    } else {
                        format!("PDF Document  •  {page_count} pages")
                    }),
            )
            .into_any_element(),
        PreviewPayload::ShellThumbnail { image, .. } => div()
            .w_full()
            .h(px(148.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                img(image.clone())
                    .w(px(128.))
                    .h(px(128.))
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element(),
        PreviewPayload::Code { lines, .. } => v_flex()
            .w_full()
            .h(px(148.))
            .p_2()
            .overflow_hidden()
            .rounded(cx.theme().radius)
            .bg(solid(p.bg_surface))
            .border_1()
            .border_color(solid(p.border_subtle))
            .font_family(cx.theme().mono_font_family.clone())
            .children(lines.iter().take(9).map(|line| {
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(solid(p.text_primary))
                    .child(StyledText::new(line.text.clone()).with_highlights(line.spans.clone()))
            }))
            .into_any_element(),
        PreviewPayload::Markdown { source, .. } => v_flex()
            .w_full()
            .h(px(140.))
            .p_2()
            .overflow_hidden()
            .rounded(cx.theme().radius)
            .bg(solid(p.bg_surface))
            .border_1()
            .border_color(solid(p.border_subtle))
            .children(source.lines().take(8).map(|l| {
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(solid(p.text_secondary))
                    .child(l.to_string())
            }))
            .into_any_element(),
        PreviewPayload::FolderSummary {
            total_items,
            files,
            folders,
            immediate_bytes,
        } => v_flex()
            .items_center()
            .gap_1p5()
            .child(render_icon_box(sys_icon, fallback_icon, fallback_hex, cx))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(solid(p.text_secondary))
                    .child(format!(
                        "{} ({}, {} • {})",
                        count_noun(*total_items, "item"),
                        count_noun(*folders, "dir"),
                        count_noun(*files, "file"),
                        format_size(*immediate_bytes, unit)
                    )),
            )
            .into_any_element(),
        _ => render_icon_box(sys_icon, fallback_icon, fallback_hex, cx).into_any_element(),
    }
}

fn render_icon_box(
    sys_icon: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    icon: LucideIcon,
    icon_hex: u32,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    if let Some(render_img) = sys_icon {
        div()
            .w(px(52.))
            .h(px(52.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                img(render_img)
                    .w(px(44.))
                    .h(px(44.))
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element()
    } else {
        div()
            .w(px(52.))
            .h(px(52.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(cx.theme().radius_lg)
            .bg(soft_tint(icon_hex, 0.14))
            .child(Icon::new(icon).large().text_color(solid(icon_hex)))
            .into_any_element()
    }
}
