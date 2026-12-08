//! Virtualized largest files view.

use super::*;

// ================================================================================================
// Top Files View
// ================================================================================================

pub(super) fn render_top_files_view(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let da = &ws.disk_analyzer;
    let count = da.top_files.len();

    v_flex()
        .id("da-top-files-root")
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
                .child(col_hdr_static("#", Some(46.), false, p))
                .child(col_hdr_static("File / Path", None, false, p))
                .child(col_hdr_static("Type", Some(76.), false, p))
                .child(col_hdr_static("Size", Some(96.), true, p))
                .child(col_hdr_static("Allocated", Some(96.), true, p))
                .child(col_hdr_static("Modified", Some(128.), true, p)),
        )
        .child(if count == 0 {
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(solid(p.text_primary))
                        .child("No matching files"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(solid(p.text_muted))
                        .child("Clear active filters to inspect the largest files."),
                )
                .into_any_element()
        } else {
            uniform_list(
                "da-top-files-list",
                count,
                cx.processor(move |this, range: Range<usize>, _window, cx| {
                    render_top_file_rows(this, range, cx)
                }),
            )
            .track_scroll(&da.files_scroll)
            .flex_1()
            .w_full()
            .into_any_element()
        })
}

fn render_top_file_rows(
    ws: &mut Workspace,
    range: Range<usize>,
    cx: &mut Context<Workspace>,
) -> Vec<impl IntoElement + use<>> {
    let p = ws.palette();
    let unit = ws.settings.size_unit;
    let da = &ws.disk_analyzer;
    let Some(tree) = &da.tree else {
        return Vec::new();
    };
    let selected = da.selected_node;

    range
        .filter_map(|ix| {
            let node_id = *da.top_files.get(ix)?;
            let node = tree.get(node_id)?;
            let is_selected = selected == Some(node_id);
            let ext = tree.ext_str(node_id);
            let color = color_for_extension(ext);
            let ext_badge: SharedString = if ext.is_empty() {
                "—".into()
            } else {
                format!(".{ext}").into()
            };
            let parent_text: SharedString = tree
                .full_path(node_id)
                .and_then(|fp| fp.parent().map(|pr| pr.to_string_lossy().into_owned()))
                .unwrap_or_default()
                .into();
            let name_ss = SharedString::new(Arc::clone(&node.name));
            let size_ss: SharedString = format_size(node.logical_size, unit).into();
            let alloc_ss: SharedString = format_size(node.allocated_size, unit).into();
            let mod_ss: SharedString = format_timestamp(node.modified_ts).into();
            let rank_ss: SharedString = format!("{}", ix + 1).into();

            Some(
                h_flex()
                    .id(("da-file-row", ix))
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .px_2()
                    .items_center()
                    .bg(if is_selected {
                        soft_tint(p.accent_primary, if p.is_dark { 0.18 } else { 0.14 })
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .border_b_1()
                    .border_color(solid(p.border_subtle))
                    .cursor_pointer()
                    .hover(move |s| {
                        if is_selected {
                            s
                        } else {
                            s.bg(solid(p.bg_elevated))
                        }
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if this.register_disk_node_click(node_id, event.click_count) {
                                this.reveal_disk_node_in_explorer(node_id, window, cx);
                            } else {
                                this.select_disk_node(node_id, false, cx);
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_disk_node_context_menu(node_id, event.position, cx);
                        }),
                    )
                    .child(
                        div()
                            .w(px(46.))
                            .flex_shrink_0()
                            .px_1p5()
                            .text_xs()
                            .text_color(solid(p.text_muted))
                            .child(rank_ss),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(px(180.))
                            .px_1p5()
                            .gap_2()
                            .items_center()
                            .overflow_hidden()
                            .child(
                                div()
                                    .w(px(7.))
                                    .h(px(7.))
                                    .flex_shrink_0()
                                    .rounded(px(2.))
                                    .bg(solid(color)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .max_w(px(300.))
                                    .truncate()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(solid(p.text_primary))
                                    .child(name_ss),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(solid(p.text_muted))
                                    .child(parent_text),
                            ),
                    )
                    .child(
                        div()
                            .w(px(76.))
                            .flex_shrink_0()
                            .px_1p5()
                            .truncate()
                            .text_xs()
                            .text_color(solid(p.text_secondary))
                            .child(ext_badge),
                    )
                    .child(
                        div()
                            .w(px(96.))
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
                            .w(px(96.))
                            .flex_shrink_0()
                            .px_1p5()
                            .text_right()
                            .text_xs()
                            .text_color(solid(p.text_secondary))
                            .child(alloc_ss),
                    )
                    .child(
                        div()
                            .w(px(128.))
                            .flex_shrink_0()
                            .px_1p5()
                            .text_right()
                            .text_xs()
                            .text_color(solid(p.text_muted))
                            .child(mod_ss),
                    ),
            )
        })
        .collect()
}
