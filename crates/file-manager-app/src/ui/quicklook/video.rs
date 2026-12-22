//! Video playback controls and preview body.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{AnyElement, Bounds, Pixels};

use super::*;

/// Formats playback timestamps as `M:SS` or `H:MM:SS`.
pub fn format_media_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "0:00".to_string();
    }
    let total = seconds.floor() as u64;
    let hrs = total / 3600;
    let mins = (total % 3600) / 60;
    let secs = total % 60;
    if hrs > 0 {
        format!("{hrs}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

pub(super) fn render_video_player_body(
    video: &VideoPlaybackState,
    fallback_payload: &PreviewPayload,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    v_flex()
        .flex_1()
        .size_full()
        .bg(solid(p.bg_base))
        .child(render_video_stage(video, fallback_payload, p, cx))
        .child(render_video_transport(video, p, cx))
}

/// The current frame (or the thumbnail until the first frame); a click toggles play / pause.
fn render_video_stage(
    video: &VideoPlaybackState,
    fallback_payload: &PreviewPayload,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    div()
        .id("ql-video-stage")
        .flex_1()
        .min_h_0()
        .w_full()
        .p_3()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.video_toggle_play(cx);
            }),
        )
        .child(video_stage_content(video, fallback_payload, p))
}

/// The current frame, else the thumbnail, else "Loading video...".
fn video_stage_content(
    video: &VideoPlaybackState,
    fallback_payload: &PreviewPayload,
    p: Palette,
) -> AnyElement {
    let picture = match (video.frame.as_ref(), fallback_payload) {
        (Some(frame), _) => frame.clone(),
        (None, PreviewPayload::ShellThumbnail { image, .. }) => image.clone(),
        (None, _) => {
            return div()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child("Loading video...")
                .into_any_element();
        }
    };
    img(picture)
        .max_w_full()
        .max_h_full()
        .object_fit(ObjectFit::Contain)
        .into_any_element()
}

/// Play / pause, position, seek bar, duration and the volume control.
fn render_video_transport(
    video: &VideoPlaybackState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(px(44.))
        .px_3p5()
        .gap_3()
        .flex_shrink_0()
        .items_center()
        .bg(solid(p.bg_elevated))
        .border_t_1()
        .border_color(solid(p.border_subtle))
        .child(render_play_toggle(video.playing, cx))
        .child(media_time_label(video.position_secs, p.text_secondary, cx))
        .child(render_seek_bar(video, p, cx))
        .child(media_time_label(video.duration_secs, p.text_muted, cx))
        .child(render_video_volume(video, p, cx))
}

fn render_play_toggle(playing: bool, cx: &mut Context<Workspace>) -> impl IntoElement {
    let (icon, tooltip) = if playing {
        (LucideIcon::Pause, "Pause (K)")
    } else {
        (LucideIcon::Play, "Play (K)")
    };
    Button::new("ql-video-play-toggle")
        .tab_stop(false)
        .xsmall()
        .ghost()
        .icon(Icon::new(icon).xsmall())
        .tooltip(tooltip)
        .on_click(cx.listener(|this, _, _, cx| {
            this.video_toggle_play(cx);
        }))
}

/// A playback time in the monospace font.
fn media_time_label(seconds: f64, color_hex: u32, cx: &mut Context<Workspace>) -> impl IntoElement {
    let label: SharedString = format_media_time(seconds).into();
    div()
        .flex_shrink_0()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(12.5))
        .text_color(solid(color_hex))
        .child(label)
}

/// The seek bar; a click seeks there.
fn render_seek_bar(
    video: &VideoPlaybackState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let progress = if video.duration_secs > 0.0 {
        (video.position_secs / video.duration_secs).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    div()
        .id("ql-video-seek-bar")
        .flex_1()
        .h(px(24.))
        .relative()
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.video_seek_to_position(ev.position.x, true, cx);
            }),
        )
        .children(slider_track(
            progress,
            12.,
            video.seek_bar_bounds.clone(),
            p,
        ))
}

/// Mute button, volume bar and percentage; scrolling over it steps the volume by 5.
fn render_video_volume(
    video: &VideoPlaybackState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let effective_vol: u8 = if video.muted {
        0
    } else {
        video.volume.min(100)
    };
    let vol_label: SharedString = format!("{effective_vol}%").into();
    h_flex()
        .id("ql-video-volume-control")
        .flex_shrink_0()
        .items_center()
        .gap_1p5()
        .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
            cx.stop_propagation();
            if let Some(step) = wheel_volume_step(ev.delta) {
                this.video_adjust_volume_step(step, cx);
            }
        }))
        .child(render_mute_toggle(effective_vol, cx))
        .child(render_volume_bar(video, effective_vol, p, cx))
        .child(
            div()
                .w(px(30.))
                .text_right()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(11.5))
                .text_color(solid(p.text_muted))
                .child(vol_label),
        )
}

/// The volume step of a wheel movement: up raises, down lowers, a tiny movement nothing.
fn wheel_volume_step(delta: ScrollDelta) -> Option<i16> {
    let dy = match delta {
        ScrollDelta::Lines(pt) => pt.y,
        ScrollDelta::Pixels(pt) => f32::from(pt.y) / 20.0,
    };
    if dy.abs() > 0.001 {
        Some(if dy > 0.0 {
            Workspace::VIDEO_VOLUME_STEP
        } else {
            -Workspace::VIDEO_VOLUME_STEP
        })
    } else {
        None
    }
}

/// The speaker button: its icon shows the volume (crossed out at 0); a click mutes.
fn render_mute_toggle(effective_vol: u8, cx: &mut Context<Workspace>) -> impl IntoElement {
    let icon = match effective_vol {
        0 => LucideIcon::VolumeX,
        1..50 => LucideIcon::Volume1,
        _ => LucideIcon::Volume2,
    };
    let tooltip = if effective_vol == 0 {
        "Unmute (M) • Scroll to adjust volume"
    } else {
        "Mute (M) • Scroll to adjust volume"
    };
    Button::new("ql-video-mute-toggle")
        .tab_stop(false)
        .xsmall()
        .ghost()
        .icon(Icon::new(icon).xsmall())
        .tooltip(tooltip)
        .on_click(cx.listener(|this, _, _, cx| {
            this.video_toggle_mute(cx);
        }))
}

/// The volume bar; a click sets the volume there.
fn render_volume_bar(
    video: &VideoPlaybackState,
    effective_vol: u8,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let vol_progress = f32::from(effective_vol) / 100.0;
    div()
        .id("ql-video-volume-bar")
        .w(px(76.))
        .h(px(24.))
        .relative()
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.video_set_volume_from_position(ev.position.x, true, cx);
            }),
        )
        .children(slider_track(
            vol_progress,
            10.,
            video.volume_bar_bounds.clone(),
            p,
        ))
}

/// Rail with filled progress, a round thumb of `thumb` px centered in a 24 px tall bar, and an
/// invisible canvas that records the bar bounds for click and drag hit-testing.
fn slider_track(
    progress: f32,
    thumb: f32,
    bounds_cell: Rc<Cell<Option<Bounds<Pixels>>>>,
    p: Palette,
) -> [AnyElement; 3] {
    [
        div()
            .w_full()
            .h(px(4.))
            .rounded(px(999.))
            .bg(solid(p.border))
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(relative(progress))
                    .bg(solid(p.accent_primary)),
            )
            .into_any_element(),
        div()
            .absolute()
            .top(px((24. - thumb) / 2.))
            .left(relative(progress))
            .ml(px(-thumb / 2.))
            .w(px(thumb))
            .h(px(thumb))
            .rounded(px(999.))
            .bg(solid(p.accent_primary))
            .into_any_element(),
        canvas(
            move |bounds, _, _| bounds_cell.set(Some(bounds)),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_volume_step_ignores_tiny_and_nan_movements() {
        let lines = |y: f32| ScrollDelta::Lines(gpui_kit::point(0., y));
        let pixels = |y: f32| ScrollDelta::Pixels(gpui_kit::point(px(0.), px(y)));
        assert_eq!(
            wheel_volume_step(lines(1.)),
            Some(Workspace::VIDEO_VOLUME_STEP)
        );
        assert_eq!(
            wheel_volume_step(lines(-1.)),
            Some(-Workspace::VIDEO_VOLUME_STEP)
        );
        assert_eq!(
            wheel_volume_step(pixels(-40.)),
            Some(-Workspace::VIDEO_VOLUME_STEP)
        );
        assert_eq!(wheel_volume_step(lines(0.0005)), None);
        assert_eq!(wheel_volume_step(pixels(0.01)), None);
        assert_eq!(wheel_volume_step(lines(f32::NAN)), None);
        assert_eq!(wheel_volume_step(pixels(f32::NAN)), None);
    }
}
