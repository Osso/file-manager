//! Extension breakdown table.

use super::*;

// ================================================================================================
// Extensions Breakdown View
// ================================================================================================

pub(super) fn render_extensions_view(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let da = &ws.disk_analyzer;
    let count = da.ext_stats.len();

    v_flex()
        .id("da-extensions-root")
        .size_full()
        .bg(p.pane_container_bg())
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .h(px(30.))
                .px_2()
                .flex_shrink_0()
                .items_center()
                .bg(p.elevated_bg())
                .border_b_1()
                .border_color(p.border_cut())
                .child(col_hdr_static("Extension", Some(160.), false, p))
                .child(col_hdr_static("% of Total", None, false, p))
                .child(col_hdr_static("Total Size", Some(110.), true, p))
                .child(col_hdr_static("Allocated", Some(110.), true, p))
                .child(col_hdr_static("Files", Some(96.), true, p)),
        )
        .child(if count == 0 {
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(solid(p.text_muted))
                        .child("No files found in scan."),
                )
                .into_any_element()
        } else {
            uniform_list(
                "da-extensions-list",
                count,
                cx.processor(move |this, range: Range<usize>, _window, cx| {
                    render_extension_rows(this, range, cx)
                }),
            )
            .track_scroll(&da.ext_scroll)
            .flex_1()
            .w_full()
            .into_any_element()
        })
}

fn render_extension_rows(
    ws: &mut Workspace,
    range: Range<usize>,
    cx: &mut Context<Workspace>,
) -> Vec<impl IntoElement + use<>> {
    let p = ws.palette();
    let unit = ws.settings.size_unit;
    let da = &ws.disk_analyzer;

    range
        .filter_map(|ix| {
            let stat = da.ext_stats.get(ix)?;
            let raw_ext = stat.ext.trim_start_matches('.').to_string();
            let color = if stat.ext == "(no extension)" {
                0x52525b
            } else {
                color_for_extension(&raw_ext)
            };
            let ext_ss: SharedString = stat.ext.clone().into();
            let pct = stat.percent_of_total;
            let pct_ss: SharedString = format!("{pct:.1}%").into();
            let size_ss: SharedString = format_size(stat.logical_size, unit).into();
            let alloc_ss: SharedString = format_size(stat.allocated_size, unit).into();
            let count_ss: SharedString = format_count(stat.file_count).into();
            let clickable_ext = if stat.ext == "(no extension)" {
                None
            } else {
                Some(raw_ext)
            };

            Some(
                h_flex()
                    .id(("da-ext-row", ix))
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .px_2()
                    .items_center()
                    .border_b_1()
                    .border_color(solid(p.border_subtle))
                    .cursor_pointer()
                    .hover(move |s| s.bg(solid(p.bg_elevated)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(ref ext) = clickable_ext {
                                this.set_disk_ext_filter(Some(ext.clone()), true, cx);
                            }
                        }),
                    )
                    .child(
                        h_flex()
                            .w(px(160.))
                            .flex_shrink_0()
                            .px_1p5()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .w(px(8.))
                                    .h(px(8.))
                                    .flex_shrink_0()
                                    .rounded(px(2.))
                                    .bg(solid(color)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(solid(p.text_primary))
                                    .child(ext_ss),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(px(140.))
                            .px_1p5()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(7.))
                                    .rounded(px(2.))
                                    .bg(solid(p.bg_elevated))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative((pct / 100.0).clamp(0.0, 1.0)))
                                            .bg(solid(color)),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(44.))
                                    .flex_shrink_0()
                                    .text_right()
                                    .text_xs()
                                    .text_color(solid(p.text_secondary))
                                    .child(pct_ss),
                            ),
                    )
                    .child(
                        div()
                            .w(px(110.))
                            .flex_shrink_0()
                            .px_1p5()
                            .text_right()
                            .text_xs()
                            .font_medium()
                            .text_color(solid(p.text_primary))
                            .child(size_ss),
                    )
                    .child(
                        div()
                            .w(px(110.))
                            .flex_shrink_0()
                            .px_1p5()
                            .text_right()
                            .text_xs()
                            .text_color(solid(p.text_secondary))
                            .child(alloc_ss),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .flex_shrink_0()
                            .px_1p5()
                            .text_right()
                            .text_xs()
                            .text_color(solid(p.text_muted))
                            .child(count_ss),
                    ),
            )
        })
        .collect()
}

pub(super) fn col_hdr_static(
    label: &'static str,
    fixed_width: Option<f32>,
    align_right: bool,
    p: Palette,
) -> impl IntoElement {
    let base = div()
        .h_full()
        .px_1p5()
        .flex()
        .items_center()
        .text_xs()
        .font_semibold()
        .text_color(solid(p.text_secondary));
    let sized = match fixed_width {
        Some(w) => base.w(px(w)).flex_shrink_0(),
        None => base.flex_1().min_w(px(140.)),
    };
    let aligned = if align_right {
        sized.justify_end()
    } else {
        sized.justify_start()
    };
    aligned.child(label)
}
