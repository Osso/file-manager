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
                disk_node_row(
                    ("da-file-row", ix),
                    node_id,
                    is_selected,
                    Workspace::show_disk_node_in_pane,
                    p,
                    cx,
                )
                .hover(move |s| {
                    if is_selected {
                        s
                    } else {
                        s.bg(solid(p.bg_elevated))
                    }
                })
                .child(cell(46., p.text_muted, rank_ss))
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
                                .text_ellipsis_middle()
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
                .child(cell(76., p.text_secondary, ext_badge).truncate())
                .child(num_cell(96., p.text_primary, size_ss).font_medium())
                .child(num_cell(96., p.text_secondary, alloc_ss))
                .child(num_cell(128., p.text_muted, mod_ss)),
            )
        })
        .collect()
}
