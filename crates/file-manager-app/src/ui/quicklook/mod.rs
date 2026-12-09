//! QuickLook modal shell and payload dispatch.

use file_manager_core::{FileEntry, SizeUnit};
use gpui_kit::{
    AnyElement, Context, MouseButton, MouseDownEvent, ObjectFit, ScrollDelta, ScrollEvent,
    SharedString, StyledText,
    assets::IconName as LucideIcon,
    base::TextView,
    canvas,
    component::{
        Disableable, Icon, Sizable, Size, StyledExt,
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        v_flex,
    },
    div, img,
    prelude::*,
    px, relative,
};

use crate::preview::PreviewPayload;
use crate::theme::{Palette, file_kind_visual, format_size, format_timestamp, soft_tint, solid};
use crate::ui::workspace::{VideoPlaybackState, Workspace};

mod payloads;
mod pdf;
mod video;

use gpui_kit::component::ActiveTheme as _;
use payloads::{preview_badge, render_preview_body};
use pdf::render_pdf_preview_body;
pub use video::format_media_time;
use video::render_video_player_body;

/// Renders the centered flat QuickLook modal triggered by `Space`.
pub fn render_quicklook_modal(
    ws: &Workspace,
    entry: &FileEntry,
    payload: &PreviewPayload,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let unit = ws.settings.size_unit;

    let active_video = ws.video_playback.as_ref().filter(|v| {
        entry
            .location
            .as_local_path()
            .is_some_and(|lp| lp == v.path.as_path())
    });
    let video_playable = active_video.is_some_and(|v| v.error.is_none());

    let badge_text = preview_badge(entry, payload, active_video, unit);
    let body = render_preview_body(ws, entry, payload, active_video, p, cx);

    let is_multipage_pdf = matches!(
        payload,
        PreviewPayload::Pdf { page_count, .. } if *page_count > 1
    );
    let footer_hint = if video_playable {
        "K Play/Pause   •   ← / → Seek 5s   •   M Mute   •   ↑ / ↓ Files   •   Space / Esc Close"
    } else if is_multipage_pdf {
        "← / → or PgUp / PgDn Pages   •   Scroll Flip pages   •   ↑ / ↓ Files   •   Enter Open   •   Space / Esc Close"
    } else {
        "↑ / ↓ Navigate files   •   Enter Open   •   Space / Esc Close"
    };

    div()
        .id("quicklook-overlay")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .child(
            div()
                .id("quicklook-backdrop")
                .absolute()
                .inset_0()
                .bg(gpui_kit::hsla(0.0, 0.0, 0.0, p.backdrop_alpha()))
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.close_quicklook(cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.close_quicklook(cx);
                    }),
                ),
        )
        .child(
            v_flex()
                .id("quicklook-card")
                .relative()
                .w(px(860.))
                .h(px(640.))
                .bg(solid(p.bg_surface))
                .border_1()
                .border_color(solid(p.border))
                .rounded(cx.theme().radius_lg)
                .overflow_hidden()
                .occlude()
                .child(render_quicklook_header(entry, badge_text, p, cx))
                // Main preview body
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_hidden()
                        .child(body),
                )
                // Footer hint strip
                .child(
                    h_flex()
                        .w_full()
                        .h(px(32.))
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
                                .child(footer_hint),
                        ),
                ),
        )
}

fn render_quicklook_header(
    entry: &FileEntry,
    badge_text: SharedString,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let (icon, icon_hex) = file_kind_visual(entry.kind, p);
    let name: SharedString = entry.name.clone().into();
    let is_dir = entry.is_dir();
    let open_loc = entry.location.clone();
    h_flex()
        .w_full()
        .h(px(42.))
        .px_3p5()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap_3()
        .bg(solid(p.bg_elevated))
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(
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
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .child(
                    Button::new("ql-open")
                        .with_size(Size::XSmall)
                        .primary()
                        .label("Open")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.close_quicklook(cx);
                            this.open_location_or_file(open_loc.clone(), is_dir, window, cx);
                        })),
                )
                .child(
                    Button::new("ql-close")
                        .with_size(Size::XSmall)
                        .ghost()
                        .icon(LucideIcon::X)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_quicklook(cx);
                        })),
                ),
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
