//! Video playback controls and preview body.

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
    let progress = if video.duration_secs > 0.0 {
        (video.position_secs / video.duration_secs).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let pos_label: SharedString = format_media_time(video.position_secs).into();
    let dur_label: SharedString = format_media_time(video.duration_secs).into();
    let bounds_cell = video.seek_bar_bounds.clone();
    let volume_bounds_cell = video.volume_bar_bounds.clone();
    let effective_vol: u8 = if video.muted {
        0
    } else {
        video.volume.min(100)
    };
    let vol_progress: f32 = effective_vol as f32 / 100.0;
    let vol_icon = if effective_vol == 0 {
        LucideIcon::VolumeX
    } else if effective_vol < 50 {
        LucideIcon::Volume1
    } else {
        LucideIcon::Volume2
    };
    let vol_label: SharedString = format!("{effective_vol}%").into();

    let stage_content = if let Some(frame) = video.frame.as_ref() {
        img(frame.clone())
            .max_w_full()
            .max_h_full()
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else if let PreviewPayload::ShellThumbnail { image, .. } = fallback_payload {
        img(image.clone())
            .max_w_full()
            .max_h_full()
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else {
        div()
            .text_xs()
            .text_color(solid(p.text_muted))
            .child("Loading video...")
            .into_any_element()
    };

    v_flex()
        .flex_1()
        .size_full()
        .bg(solid(p.bg_base))
        // Video frame canvas (click anywhere on video to play/pause)
        .child(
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
                .child(stage_content),
        )
        // Flat video transport & seek bar (shown ONLY for videos, never for GIFs)
        .child(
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
                .child(
                    Button::new("ql-video-play-toggle")
                        .with_size(Size::XSmall)
                        .ghost()
                        .icon(if video.playing {
                            LucideIcon::Pause
                        } else {
                            LucideIcon::Play
                        })
                        .tooltip(if video.playing {
                            "Pause (K)"
                        } else {
                            "Play (K)"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.video_toggle_play(cx);
                        })),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(12.5))
                        .text_color(solid(p.text_secondary))
                        .child(pos_label),
                )
                .child(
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
                        // Track rail + filled progress
                        .child(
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
                                ),
                        )
                        // Playhead thumb
                        .child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .left(relative(progress))
                                .ml(px(-6.))
                                .w(px(12.))
                                .h(px(12.))
                                .rounded(px(999.))
                                .bg(solid(p.accent_primary)),
                        )
                        // Zero-cost bounds measurer for click & drag scrubbing
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    bounds_cell.set(Some(bounds));
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(12.5))
                        .text_color(solid(p.text_muted))
                        .child(dur_label),
                )
                .child(
                    h_flex()
                        .id("ql-video-volume-control")
                        .flex_shrink_0()
                        .items_center()
                        .gap_1p5()
                        .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                            cx.stop_propagation();
                            let dy = match ev.delta {
                                ScrollDelta::Lines(pt) => pt.y,
                                ScrollDelta::Pixels(pt) => f32::from(pt.y) / 20.0,
                            };
                            if dy.abs() > 0.001 {
                                let step = if dy > 0.0 { 5 } else { -5 };
                                this.video_adjust_volume_step(step, cx);
                            }
                        }))
                        .child(
                            Button::new("ql-video-mute-toggle")
                                .with_size(Size::XSmall)
                                .ghost()
                                .icon(vol_icon)
                                .tooltip(if effective_vol == 0 {
                                    "Unmute (M) • Scroll to adjust volume"
                                } else {
                                    "Mute (M) • Scroll to adjust volume"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.video_toggle_mute(cx);
                                })),
                        )
                        .child(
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
                                        this.video_set_volume_from_position(
                                            ev.position.x,
                                            true,
                                            cx,
                                        );
                                    }),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(4.))
                                        .rounded(px(999.))
                                        .bg(solid(p.border))
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(vol_progress))
                                                .bg(solid(p.accent_primary)),
                                        ),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .top(px(7.))
                                        .left(relative(vol_progress))
                                        .ml(px(-5.))
                                        .w(px(10.))
                                        .h(px(10.))
                                        .rounded(px(999.))
                                        .bg(solid(p.accent_primary)),
                                )
                                .child(
                                    canvas(
                                        move |bounds, _, _| {
                                            volume_bounds_cell.set(Some(bounds));
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .inset_0(),
                                ),
                        )
                        .child(
                            div()
                                .w(px(30.))
                                .text_right()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_size(px(11.5))
                                .text_color(solid(p.text_muted))
                                .child(vol_label),
                        ),
                ),
        )
}
