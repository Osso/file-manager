//! QuickLook modal shell and payload dispatch.

use crate::ui::modals::{modal_backdrop, modal_card};
use file_manager_core::{FileEntry, SizeUnit};
use gpui_kit::{
    AnyElement, Context, MouseButton, MouseDownEvent, ObjectFit, ScrollDelta, ScrollEvent,
    ScrollHandle, SharedString, StyledText,
    assets::IconName as LucideIcon,
    base::TextView,
    canvas,
    component::{
        Disableable, Icon, Sizable, Size, StyledExt,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div, img,
    prelude::*,
    px, relative,
};

use crate::preview::PreviewPayload;
use crate::theme::{
    Palette, file_kind_visual, format_entry_size, format_size, format_timestamp, soft_tint, solid,
};
use crate::ui::workspace::{VideoPlaybackState, Workspace};

mod payloads;
mod pdf;
mod video;

use gpui_kit::component::ActiveTheme as _;
use payloads::{preview_badge, render_preview_body};
pub(crate) use pdf::is_fit_zoom;
use pdf::render_pdf_preview_body;
pub use video::format_media_time;
use video::render_video_player_body;

const CARD_SIZE: (f32, f32) = (860., 640.);
const HEADER_HEIGHT: f32 = 42.;
const FOOTER_HEIGHT: f32 = 32.;

/// The image area inside the card border, header, footer and one rem of padding.
pub(crate) fn image_area(window: &gpui_kit::Window) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let viewport = window.viewport_size();
    let inset = window.rem_size() + px(1.);
    let width = px(CARD_SIZE.0) - inset * 2.;
    let height = px(CARD_SIZE.1 - HEADER_HEIGHT - FOOTER_HEIGHT) - inset * 2.;
    let left = (viewport.width - width) / 2.;
    let top = (viewport.height - height + px(HEADER_HEIGHT - FOOTER_HEIGHT)) / 2.;
    gpui_kit::Bounds::new(gpui_kit::point(left, top), gpui_kit::size(width, height))
}

/// Renders the centered flat QuickLook modal triggered by `Space`.
pub fn render_quicklook_modal(
    ws: &Workspace,
    entry: &FileEntry,
    payload: &PreviewPayload,
    opacity: f32,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    div()
        .id("quicklook-overlay")
        .opacity(opacity)
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .child(modal_backdrop(
            "quicklook-backdrop",
            p,
            cx,
            |this, _, cx| this.close_quicklook(cx),
        ))
        .child(render_quicklook_card(ws, entry, payload, cx))
}

/// The modal card: header, preview body and key hints.
fn render_quicklook_card(
    ws: &Workspace,
    entry: &FileEntry,
    payload: &PreviewPayload,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let active_video = playback_of(ws, entry);
    let video_playable = active_video.is_some_and(|v| v.error.is_none());
    let badge_text = preview_badge(entry, payload, active_video, ws.settings.size_unit);
    let body = render_preview_body(ws, entry, payload, active_video, p, cx);
    modal_card("quicklook-card", CARD_SIZE.0, p, cx)
        .relative()
        .h(px(CARD_SIZE.1))
        .child(render_quicklook_header(entry, badge_text, p, cx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(body),
        )
        .child(render_quicklook_footer(
            footer_hint(payload, video_playable),
            p,
        ))
}

/// The video playback of `entry`, when it is the video being played.
fn playback_of<'a>(ws: &'a Workspace, entry: &FileEntry) -> Option<&'a VideoPlaybackState> {
    let path = entry.location.as_local_path()?;
    ws.video_playback
        .as_ref()
        .filter(|v| v.path.as_path() == path)
}

/// The keys the footer lists for this preview.
fn footer_hint(payload: &PreviewPayload, video_playable: bool) -> &'static str {
    if video_playable {
        return "K Play/Pause   •   ← / → Seek 5s   •   M Mute   •   + / − Volume   •   ↑ / ↓ Files   •   Space / Esc Close";
    }
    match payload {
        PreviewPayload::Pdf { page_count, .. } if *page_count > 1 => {
            "← / → or PgUp / PgDn Pages   •   + / − / 0 Zoom   •   ↑ / ↓ Files   •   Enter Open   •   Space / Esc Close"
        }
        PreviewPayload::Pdf { .. } => {
            "+ / − / 0 Zoom   •   ↑ / ↓ Files   •   Enter Open   •   Space / Esc Close"
        }
        PreviewPayload::Markdown { .. } | PreviewPayload::Code { .. } => {
            "Shift+↑ / ↓ / PgUp / PgDn Scroll   •   ↑ / ↓ Files   •   Enter Open   •   Space / Esc Close"
        }
        _ => "↑ / ↓ Navigate files   •   Enter Open   •   Space / Esc Close",
    }
}

/// The footer strip with the key hints.
fn render_quicklook_footer(hint: &'static str, p: Palette) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(px(FOOTER_HEIGHT))
        .px_3p5()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .bg(solid(p.bg_elevated))
        .border_t_1()
        .border_color(solid(p.border_subtle))
        .child(
            div()
                .text_size(px(13.))
                .text_color(solid(p.text_muted))
                .child(hint),
        )
}

/// Icon, name and badge on the left; Open and close on the right.
fn render_quicklook_header(
    entry: &FileEntry,
    badge_text: SharedString,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(px(HEADER_HEIGHT))
        .px_3p5()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap_3()
        .bg(solid(p.bg_elevated))
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(render_quicklook_title(entry, badge_text, p, cx))
        .child(render_quicklook_buttons(entry, cx))
}

fn render_quicklook_title(
    entry: &FileEntry,
    badge_text: SharedString,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let (icon, icon_hex) = file_kind_visual(entry.kind, p);
    let name = crate::ui::single_line_name(entry.name.clone().into());
    h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(Icon::new(icon).small().text_color(solid(icon_hex)))
        .child(
            div()
                .truncate()
                .text_sm()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child(name),
        )
        .child(
            div()
                .flex_shrink_0()
                .px_2()
                .py_0p5()
                .rounded(cx.theme().radius)
                .bg(solid(p.bg_base))
                .border_1()
                .border_color(solid(p.border_subtle))
                .text_size(px(13.))
                .text_color(solid(p.text_secondary))
                .child(badge_text),
        )
}

/// Open (not for a file inside an archive, which has no app to open it: Enter on it shows
/// this preview) and close.
fn render_quicklook_buttons(entry: &FileEntry, cx: &mut Context<Workspace>) -> impl IntoElement {
    let is_dir = entry.is_dir();
    let open_loc = entry.location.clone();
    let can_open = is_dir || open_loc.as_local_path().is_some();
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1p5()
        .when(can_open, |el| {
            el.child(
                Button::new("ql-open")
                    .tab_stop(false)
                    .with_size(Size::XSmall)
                    .primary()
                    .label("Open")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_quicklook(cx);
                        this.open_location_or_file(open_loc.clone(), is_dir, window, cx);
                    })),
            )
        })
        .child(
            Button::new("ql-close")
                .tab_stop(false)
                .with_size(Size::XSmall)
                .ghost()
                .icon(LucideIcon::X)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_quicklook(cx);
                })),
        )
}

struct PdfViewData {
    image: std::sync::Arc<gpui_kit::RenderImage>,
    page_index: u32,
    page_count: u32,
    page_width: u32,
    page_height: u32,
    loading_page: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_media_time_cleanly() {
        assert_eq!(format_media_time(0.0), "0:00");
        assert_eq!(format_media_time(-5.0), "0:00");
        assert_eq!(format_media_time(f64::NAN), "0:00");
        assert_eq!(format_media_time(9.8), "0:09");
        assert_eq!(format_media_time(65.4), "1:05");
        assert_eq!(format_media_time(3661.0), "1:01:01");
    }
}
