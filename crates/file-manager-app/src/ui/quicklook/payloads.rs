//! QuickLook payload badges and preview bodies.

use std::sync::Arc;

use super::*;
use crate::preview::HighlightedLine;
use crate::theme::count_items;
use file_manager_core::count_noun;
use gpui_kit::RenderImage;
use gpui_kit::component::ActiveTheme as _;

/// The line under the QuickLook title: the playing video's size and length, else what the
/// preview shows (image size, PDF page, lines of code, folder counts), else the type.
pub(super) fn preview_badge(
    entry: &FileEntry,
    payload: &PreviewPayload,
    active_video: Option<&VideoPlaybackState>,
    unit: SizeUnit,
) -> SharedString {
    match active_video.filter(|v| v.error.is_none()) {
        Some(video) => video_badge(video, entry, unit),
        None => payload_badge(entry, payload, unit),
    }
}

fn video_badge(video: &VideoPlaybackState, entry: &FileEntry, unit: SizeUnit) -> SharedString {
    if video.native_width > 0 && video.duration_secs > 0.0 {
        format!(
            "{}×{}  •  {}",
            video.native_width,
            video.native_height,
            format_media_time(video.duration_secs)
        )
        .into()
    } else if video.native_width > 0 {
        format!("{}×{}", video.native_width, video.native_height).into()
    } else {
        format_entry_size(entry, unit)
            .map(|size| format!("{}  •  {size}", entry.type_label))
            .unwrap_or_else(|| entry.type_label.clone())
            .into()
    }
}

fn payload_badge(entry: &FileEntry, payload: &PreviewPayload, unit: SizeUnit) -> SharedString {
    match payload {
        PreviewPayload::Image {
            orig_width,
            orig_height,
            frame_count,
            ..
        } => {
            let dimensions = format!("{orig_width}×{orig_height}");
            image_badge(entry, dimensions, *frame_count > 1, unit)
        }
        PreviewPayload::Pdf {
            page_index,
            page_count,
            ..
        } => pdf_badge(*page_index, *page_count),
        PreviewPayload::FolderSummary {
            total_items,
            more,
            folders,
            files,
            ..
        } => folder_badge_text((*total_items, *more), *folders, *files),
        PreviewPayload::ShellThumbnail { subtitle, .. } => subtitle.clone().into(),
        _ => text_badge(payload).unwrap_or_else(|| entry.type_label.clone().into()),
    }
}

/// The badge of a code or Markdown preview; `None` for other previews.
fn text_badge(payload: &PreviewPayload) -> Option<SharedString> {
    match payload {
        PreviewPayload::Code {
            language,
            lines,
            truncated,
            not_utf8,
        } => Some(code_badge(language, lines.len(), *truncated, *not_utf8)),
        PreviewPayload::Markdown {
            truncated,
            not_utf8,
            ..
        } => Some(markdown_badge(*truncated, *not_utf8)),
        _ => None,
    }
}

/// "1920×1080  •  Animated  •  2.1 MiB".
fn image_badge(
    entry: &FileEntry,
    dimensions: String,
    animated: bool,
    unit: SizeUnit,
) -> SharedString {
    let size_str = format_entry_size(entry, unit).unwrap_or_default();
    let animated = if animated { "  •  Animated" } else { "" };
    format!("{dimensions}{animated}  •  {size_str}").into()
}

fn markdown_badge(truncated: bool, not_utf8: bool) -> SharedString {
    let mut badge = "Markdown".to_string();
    if truncated {
        badge.push_str(" (truncated)");
    }
    if not_utf8 {
        badge.push_str(" — not UTF-8");
    }
    badge.into()
}

fn code_badge(language: &str, line_count: usize, truncated: bool, not_utf8: bool) -> SharedString {
    let more = if truncated { "+" } else { "" };
    let not_utf8 = if not_utf8 { "  •  Not UTF-8" } else { "" };
    format!(
        "{language}  •  {}{more}{not_utf8}",
        count_noun(line_count, "line")
    )
    .into()
}

/// "12 items (2 folders, 10 files)".
fn folder_badge_text(
    (total_items, more): (usize, bool),
    folders: usize,
    files: usize,
) -> SharedString {
    format!(
        "{} ({})",
        count_items(total_items, more),
        folders_and_files(folders, files)
    )
    .into()
}

/// "2 folders, 5 files".
fn folders_and_files(folders: usize, files: usize) -> String {
    format!(
        "{}, {}",
        count_noun(folders, "folder"),
        count_noun(files, "file")
    )
}

fn pdf_badge(page_index: u32, page_count: u32) -> SharedString {
    if page_count <= 1 {
        "PDF  •  1 page".into()
    } else {
        format!(
            "PDF  •  Page {} of {page_count}",
            page_index.saturating_add(1)
        )
        .into()
    }
}

pub(super) fn render_preview_body(
    ws: &Workspace,
    entry: &FileEntry,
    payload: &PreviewPayload,
    active_video: Option<&VideoPlaybackState>,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    if let Some(video) = active_video.filter(|v| v.error.is_none()) {
        return render_video_player_body(video, payload, p, cx).into_any_element();
    }
    let unit = ws.settings.size_unit;
    let video_err = active_video.and_then(|v| v.error.as_deref());
    match payload {
        PreviewPayload::Loading => v_flex()
            .flex_1()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_xs()
                    .text_color(solid(p.text_muted))
                    .child("Loading preview..."),
            )
            .into_any_element(),
        // Static images AND animated GIFs / animated WebPs (pure looping animation, NO video controls).
        PreviewPayload::Image { image, .. } => div()
            .flex_1()
            .size_full()
            .p_4()
            .flex()
            .items_center()
            .justify_center()
            .bg(solid(p.bg_base))
            .child(
                img(image.clone())
                    .id(("ql-preview-img", ws.preview_generation))
                    .max_w_full()
                    .max_h_full()
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element(),
        PreviewPayload::Pdf {
            image,
            page_index,
            page_count,
            page_width,
            page_height,
            loading_page,
        } => render_pdf_preview_body(
            ws,
            PdfViewData {
                image: image.clone(),
                page_index: *page_index,
                page_count: *page_count,
                page_width: *page_width,
                page_height: *page_height,
                loading_page: *loading_page,
            },
            p,
            cx,
        )
        .into_any_element(),
        PreviewPayload::ShellThumbnail { image, .. } => {
            render_thumbnail_body(entry, image.clone(), video_err, unit, p).into_any_element()
        }
        PreviewPayload::Markdown {
            source, not_utf8, ..
        } => crate::ui::scroll_pane(
            v_flex()
                .id("quicklook-markdown-scroll")
                .track_scroll(&ws.quicklook_scroll)
                .overflow_y_scroll()
                .p_5()
                .bg(solid(p.bg_base))
                .when(*not_utf8, |el| el.child(not_utf8_note(p)))
                .child(TextView::markdown("quicklook-md-view", source.clone())),
            &ws.quicklook_scroll,
        )
        .flex_1()
        .size_full()
        .into_any_element(),
        PreviewPayload::Code {
            lines,
            truncated,
            not_utf8,
            ..
        } => render_code_body(lines, *truncated, *not_utf8, &ws.quicklook_scroll, p, cx)
            .into_any_element(),
        PreviewPayload::FolderSummary {
            total_items,
            more,
            files,
            folders,
            immediate_bytes,
        } => render_folder_summary(
            (*total_items, *more),
            [*files, *folders],
            *immediate_bytes,
            unit,
            p,
            cx,
        )
        .into_any_element(),
        PreviewPayload::ReadError { reason }
        | PreviewPayload::ArchivePassword { reason }
        | PreviewPayload::Unsupported { reason } => {
            render_unsupported_body(entry, video_err.unwrap_or(reason), p).into_any_element()
        }
    }
}

/// Large system thumbnail with size and mtime (and the video error when playback failed).
fn render_thumbnail_body(
    entry: &FileEntry,
    image: Arc<RenderImage>,
    video_err: Option<&str>,
    unit: SizeUnit,
    p: Palette,
) -> impl IntoElement {
    let size = format_entry_size(entry, unit).unwrap_or_else(|| entry.type_label.clone());
    v_flex()
        .flex_1()
        .size_full()
        .p_6()
        .gap_4()
        .items_center()
        .justify_center()
        .bg(solid(p.bg_base))
        .child(
            img(image)
                .w(px(280.))
                .h(px(280.))
                .object_fit(ObjectFit::Contain),
        )
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_secondary))
                .child(format!(
                    "{size}  •  Modified {}",
                    format_timestamp(entry.modified_secs)
                )),
        )
        .when_some(video_err, |el, err_msg| {
            el.child(
                div()
                    .text_xs()
                    .text_color(solid(p.text_muted))
                    .child(err_msg.to_string()),
            )
        })
}

/// Kind icon, type label and the reason no preview is available.
fn render_unsupported_body(entry: &FileEntry, reason: &str, p: Palette) -> impl IntoElement {
    let (icon, icon_hex) = file_kind_visual(entry.kind, p);
    v_flex()
        .flex_1()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .bg(solid(p.bg_base))
        .child(Icon::new(icon).large().text_color(solid(icon_hex)))
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child(entry.type_label.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child(reason.to_string()),
        )
}

/// Syntax-highlighted source lines with a line-number gutter.
fn render_code_body(
    lines: &[HighlightedLine],
    truncated: bool,
    not_utf8: bool,
    scroll: &ScrollHandle,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    crate::ui::scroll_pane(
        v_flex()
            .id("quicklook-code-scroll")
            .track_scroll(scroll)
            .overflow_y_scroll()
            .p_3()
            .bg(solid(p.bg_base))
            .font_family(cx.theme().mono_font_family.clone())
            .when(not_utf8, |el| el.child(not_utf8_note(p)))
            .children(lines.iter().map(|line| render_code_line(line, p)))
            .when(truncated, |el| el.child(truncation_note(lines.len(), p))),
        scroll,
    )
    .flex_1()
    .size_full()
}

/// One numbered, highlighted source line.
fn render_code_line(line: &HighlightedLine, p: Palette) -> impl IntoElement {
    let ln: SharedString = format!("{:>4}", line.line_number).into();
    let styled = StyledText::new(line.text.clone()).with_highlights(line.spans.clone());
    h_flex()
        .w_full()
        .gap_3()
        .items_start()
        .child(
            div()
                .w(px(42.))
                .flex_shrink_0()
                .text_right()
                .text_size(px(12.5))
                .text_color(solid(p.text_muted))
                .child(ln),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(14.))
                .text_color(solid(p.text_primary))
                .child(styled),
        )
}

/// Says the source was not UTF-8 and invalid bytes show as U+FFFD.
fn not_utf8_note(p: Palette) -> impl IntoElement {
    div()
        .pb_2()
        .text_xs()
        .text_color(solid(p.text_muted))
        .child("Not UTF-8: some characters cannot be shown")
}

/// Says the preview stops after `shown` lines.
fn truncation_note(shown: usize, p: Palette) -> impl IntoElement {
    div()
        .pt_3()
        .text_xs()
        .text_color(solid(p.text_muted))
        .child(format!(
            "Preview shows the first {}.",
            count_noun(shown, "line")
        ))
}

fn render_folder_summary(
    (total_items, more): (usize, bool),
    [files, folders]: [usize; 2],
    immediate_bytes: u64,
    unit: SizeUnit,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    v_flex()
        .flex_1()
        .size_full()
        .items_center()
        .justify_center()
        .gap_3()
        .bg(solid(p.bg_base))
        .child(folder_badge(p, cx))
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child(format!("Contains {}", count_items(total_items, more))),
        )
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_secondary))
                .child(format!(
                    "{}  •  {} ({})",
                    count_noun(folders, "folder"),
                    count_noun(files, "file"),
                    format_size(immediate_bytes, unit)
                )),
        )
}

/// The folder icon on an accent-tinted square.
fn folder_badge(p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    div()
        .w(px(64.))
        .h(px(64.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius_lg)
        .bg(soft_tint(p.accent_primary, 0.14))
        .child(
            Icon::new(LucideIcon::Folder)
                .large()
                .text_color(solid(p.accent_primary)),
        )
}
