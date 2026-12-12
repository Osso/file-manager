//! Inline file preview for the Columns view preview column.

use std::sync::Arc;

use gpui_kit::{
    ObjectFit, RenderImage, StyledText,
    assets::IconName as LucideIcon,
    component::{Icon, Sizable as _, v_flex},
    div, img,
    prelude::*,
    px,
};

use crate::preview::PreviewPayload;
use crate::theme::{Palette, count_items, file_kind_visual, format_size, soft_tint, solid};
use file_manager_core::{FileKind, count_noun};
use gpui_kit::component::ActiveTheme as _;

/// Small preview of the selected entry; kinds without one show the entry's tinted icon.
pub(super) fn render_inline_preview(
    payload: &PreviewPayload,
    preview_gen: u64,
    kind: FileKind,
    unit: file_manager_core::SizeUnit,
    p: Palette,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let (icon, icon_hex) = file_kind_visual(kind, p);
    match payload {
        PreviewPayload::Image {
            image,
            orig_width,
            orig_height,
            frame_count,
        } => render_captioned_image(
            image,
            ("insp-preview-img", preview_gen),
            164.,
            if *frame_count > 1 {
                format!("{orig_width} × {orig_height}  •  Animated")
            } else {
                format!("{orig_width} × {orig_height}")
            },
            p,
        )
        .into_any_element(),
        PreviewPayload::Pdf {
            image, page_count, ..
        } => render_captioned_image(
            image,
            ("insp-preview-pdf", preview_gen),
            172.,
            if *page_count == 1 {
                "PDF Document  •  1 page".to_string()
            } else {
                format!("PDF Document  •  {page_count} pages")
            },
            p,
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
        PreviewPayload::Code {
            lines, not_utf8, ..
        } => render_text_panel(148., p, cx)
            .font_family(cx.theme().mono_font_family.clone())
            .children(lines.iter().take(9).map(|line| {
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(solid(p.text_primary))
                    .child(StyledText::new(line.text.clone()).with_highlights(line.spans.clone()))
            }))
            .when(*not_utf8, |el| el.child(not_utf8_note(p)))
            .into_any_element(),
        PreviewPayload::Markdown {
            source, not_utf8, ..
        } => render_text_panel(140., p, cx)
            .children(source.lines().take(8).map(|l| {
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(solid(p.text_secondary))
                    .child(l.to_string())
            }))
            .when(*not_utf8, |el| el.child(not_utf8_note(p)))
            .into_any_element(),
        PreviewPayload::FolderSummary {
            total_items,
            more,
            files,
            folders,
            immediate_bytes,
        } => v_flex()
            .items_center()
            .gap_1p5()
            .child(render_icon_box(icon, icon_hex, cx))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(solid(p.text_secondary))
                    .child(format!(
                        "{} ({}, {} • {})",
                        count_items(*total_items, *more),
                        count_noun(*folders, "dir"),
                        count_noun(*files, "file"),
                        format_size(*immediate_bytes, unit)
                    )),
            )
            .into_any_element(),
        // The reason, as QuickLook shows it: a damaged file must not look like any other.
        PreviewPayload::ReadError { reason }
        | PreviewPayload::ArchivePassword { reason }
        | PreviewPayload::Unsupported { reason } => v_flex()
            .items_center()
            .gap_1p5()
            .child(render_icon_box(icon, icon_hex, cx))
            .child(
                div()
                    .px_2()
                    .text_center()
                    .text_size(px(12.))
                    .text_color(solid(p.text_muted))
                    .child(reason.clone()),
            )
            .into_any_element(),
        PreviewPayload::Loading => render_icon_box(icon, icon_hex, cx).into_any_element(),
    }
}

/// An image scaled to fit a `height`-px box, with a muted caption line under it.
fn render_captioned_image(
    image: &Arc<RenderImage>,
    id: (&'static str, u64),
    height: f32,
    caption: String,
    p: Palette,
) -> impl IntoElement {
    v_flex()
        .w_full()
        .items_center()
        .gap_1()
        .child(
            div()
                .w_full()
                .h(px(height))
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(
                    img(image.clone())
                        .id(id)
                        .max_w_full()
                        .max_h_full()
                        .object_fit(ObjectFit::Contain),
                ),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(solid(p.text_muted))
                .child(caption),
        )
}

/// Says the source was not UTF-8 and invalid bytes show as U+FFFD.
fn not_utf8_note(p: Palette) -> impl IntoElement {
    div()
        .pt_1p5()
        .text_size(px(11.))
        .text_color(solid(p.text_muted))
        .child("Not UTF-8: some characters cannot be shown")
}

/// The bordered surface box that holds the first lines of a text file.
fn render_text_panel(height: f32, p: Palette, cx: &gpui_kit::App) -> gpui_kit::Div {
    v_flex()
        .w_full()
        .h(px(height))
        .p_2()
        .overflow_hidden()
        .rounded(cx.theme().radius)
        .bg(solid(p.bg_surface))
        .border_1()
        .border_color(solid(p.border_subtle))
}

fn render_icon_box(icon: LucideIcon, icon_hex: u32, cx: &gpui_kit::App) -> impl IntoElement {
    div()
        .w(px(52.))
        .h(px(52.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius_lg)
        .bg(soft_tint(icon_hex, 0.14))
        .child(Icon::new(icon).large().text_color(solid(icon_hex)))
}
