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
    let ws: &Workspace = ws;
    range
        .filter_map(|ix| render_top_file_row(ws, ix, cx))
        .collect()
}

/// Row `ix` of the largest files: rank, name with its folder, extension, sizes and date.
/// Clicking it shows the file in the pane.
fn render_top_file_row(
    ws: &Workspace,
    ix: usize,
    cx: &mut Context<Workspace>,
) -> Option<gpui_kit::Stateful<gpui_kit::Div>> {
    let p = ws.palette();
    let da = &ws.disk_analyzer;
    let tree = da.tree.as_ref()?;
    let node_id = *da.top_files.get(ix)?;
    let node = tree.get(node_id)?;
    let is_selected = da.selected_node == Some(node_id);
    let ext = tree.ext_str(node_id);
    let name = SharedString::new(Arc::clone(&node.name));
    let color = color_for_extension(ext);
    let name_cell = top_file_name_cell(name, parent_folder_text(tree, node_id), color, p);
    let row = disk_node_row(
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
    .child(cell(46., p.text_muted, format!("{}", ix + 1).into()))
    .child(name_cell)
    .child(cell(76., p.text_secondary, extension_badge(ext)).truncate())
    .children(top_file_total_cells(node, ws.settings.size_unit, p));
    Some(row)
}

/// ".ext", or a dash for a file without an extension.
fn extension_badge(ext: &str) -> SharedString {
    if ext.is_empty() {
        "—".into()
    } else {
        crate::ui::single_line_name(format!(".{ext}").into())
    }
}

/// The folder holding `node_id`, or empty.
fn parent_folder_text(tree: &DiskTree, node_id: NodeId) -> SharedString {
    crate::ui::single_line_name(
        tree.full_path(node_id)
            .and_then(|fp| fp.parent().map(|pr| pr.to_string_lossy().into_owned()))
            .unwrap_or_default()
            .into(),
    )
}

/// Colour swatch, file name, and its folder in muted text.
fn top_file_name_cell(
    name: SharedString,
    parent_text: SharedString,
    color: u32,
    p: Palette,
) -> impl IntoElement {
    h_flex()
        .flex_1()
        .min_w(col_width(140.))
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
            crate::ui::file_name_label(name)
                .flex_shrink_0()
                .max_w(px(300.))
                .text_xs()
                .font_medium()
                .text_color(solid(p.text_primary)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child(parent_text),
        )
}

/// Total Size, Allocated and Modified cells.
fn top_file_total_cells(
    node: &file_manager_disk::FileNode,
    unit: SizeUnit,
    p: Palette,
) -> [gpui_kit::Div; 3] {
    [
        num_cell(
            96.,
            p.text_primary,
            format_size(node.logical_size, unit).into(),
        )
        .font_medium(),
        num_cell(
            96.,
            p.text_secondary,
            format_size(node.allocated_size, unit).into(),
        ),
        num_cell(
            128.,
            p.text_muted,
            format_timestamp(node.modified_ts).into(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use file_manager_disk::NodeFlags;
    use std::path::PathBuf;

    #[test]
    fn parent_folder_text_is_single_line_and_full_path_unchanged() {
        let mut tree = DiskTree::new_root("root", PathBuf::from("/"), false);
        let folder = tree.add_node(0, "a\r\nb", 0, 0, 0, NodeFlags::DIR);
        let file_id = tree.add_node(folder, "child.txt", 1, 1, 0, NodeFlags::empty());

        let text = parent_folder_text(&tree, file_id);

        assert!(!text.contains(['\r', '\n']), "{text:?}");
        assert_eq!(text.as_ref(), "/a␍␊b");
        assert_eq!(
            tree.full_path(file_id).unwrap(),
            PathBuf::from("/a\r\nb/child.txt")
        );
    }
}
