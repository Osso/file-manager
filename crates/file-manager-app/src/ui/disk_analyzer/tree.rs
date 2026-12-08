//! Virtualized tree table and volume capacity columns.

use super::*;

// ================================================================================================
// Virtualized Tree-Table View
// ================================================================================================

pub(super) fn render_tree_table(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let da = &ws.disk_analyzer;
    let row_count = da.visible_rows.len();
    let show_volume_cols = da.tree.as_ref().is_some_and(|tree| {
        tree_has_volume_capacity_columns(da.target.as_ref(), tree, &ws.volumes)
    });

    v_flex()
        .id("da-tree-table-root")
        .size_full()
        .bg(p.pane_container_bg())
        .overflow_hidden()
        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
            if !*hovered {
                this.set_disk_list_hovered(None, cx);
            }
        }))
        .child(render_tree_header(da.sort, show_volume_cols, p, cx))
        .child(if row_count == 0 {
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
                        .child("No matching items"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(solid(p.text_muted))
                        .child("Clear the filter or scan another drive."),
                )
                .into_any_element()
        } else {
            uniform_list(
                "da-tree-virtual-list",
                row_count,
                cx.processor(move |this, range: Range<usize>, _window, cx| {
                    render_tree_rows(this, range, cx)
                }),
            )
            .track_scroll(&da.tree_scroll)
            .flex_1()
            .w_full()
            .into_any_element()
        })
}

fn render_tree_header(
    sort: DiskSortSpec,
    show_volume_cols: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(px(30.))
        .px_2()
        .flex_shrink_0()
        .items_center()
        .bg(p.elevated_bg())
        .border_b_1()
        .border_color(p.border_cut())
        .child(tree_header_cell(
            TreeHeaderCell {
                id: "da-hdr-name",
                label: "Name",
                col: DiskSortColumn::Name,
                fixed_width: None,
                align_right: false,
            },
            sort,
            p,
            cx,
        ))
        .child(tree_header_cell(
            TreeHeaderCell {
                id: "da-hdr-pct",
                label: "Usage / %",
                col: DiskSortColumn::PercentOfParent,
                fixed_width: Some(120.),
                align_right: false,
            },
            sort,
            p,
            cx,
        ))
        .child(tree_header_cell(
            TreeHeaderCell {
                id: "da-hdr-size",
                label: "Total Size",
                col: DiskSortColumn::LogicalSize,
                fixed_width: Some(92.),
                align_right: true,
            },
            sort,
            p,
            cx,
        ))
        .child(tree_header_cell(
            TreeHeaderCell {
                id: "da-hdr-alloc",
                label: "Allocated",
                col: DiskSortColumn::AllocatedSize,
                fixed_width: Some(92.),
                align_right: true,
            },
            sort,
            p,
            cx,
        ))
        .when(show_volume_cols, |el| {
            el.child(col_hdr_static("Free Space", Some(92.), true, p))
                .child(col_hdr_static("Capacity", Some(92.), true, p))
        })
        .child(tree_header_cell(
            TreeHeaderCell {
                id: "da-hdr-items",
                label: "Items",
                col: DiskSortColumn::ItemCount,
                fixed_width: Some(84.),
                align_right: true,
            },
            sort,
            p,
            cx,
        ))
        .child(tree_header_cell(
            TreeHeaderCell {
                id: "da-hdr-mod",
                label: "Modified",
                col: DiskSortColumn::Modified,
                fixed_width: Some(124.),
                align_right: true,
            },
            sort,
            p,
            cx,
        ))
}

struct TreeHeaderCell {
    id: &'static str,
    label: &'static str,
    col: DiskSortColumn,
    fixed_width: Option<f32>,
    align_right: bool,
}

fn tree_header_cell(
    cell: TreeHeaderCell,
    sort: DiskSortSpec,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let TreeHeaderCell {
        id,
        label,
        col,
        fixed_width,
        align_right,
    } = cell;
    let is_active = sort.column == col;
    let base = div()
        .id(id)
        .h_full()
        .px_1p5()
        .flex()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .text_xs()
        .font_semibold()
        .text_color(if is_active {
            solid(p.text_primary)
        } else {
            solid(p.text_secondary)
        })
        .hover(move |s| s.text_color(solid(p.text_primary)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_disk_sort_column(col, cx);
        }));

    let sized = match fixed_width {
        Some(w) => base.w(px(w)).flex_shrink_0(),
        None => base.flex_1().min_w(px(180.)),
    };
    let aligned = if align_right {
        sized.justify_end()
    } else {
        sized.justify_start()
    };

    aligned.child(label).when(is_active, |el| {
        el.child(
            Icon::new(if sort.descending {
                IconName::ArrowDown
            } else {
                IconName::ArrowUp
            })
            .xsmall(),
        )
    })
}

fn normalize_drive_key(raw: &str) -> String {
    raw.trim()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

fn find_volume_by_label<'a>(volumes: &'a [VolumeInfo], name: &str) -> Option<&'a VolumeInfo> {
    let key = normalize_drive_key(name);
    if key.is_empty() {
        return None;
    }
    volumes.iter().find(|v| {
        normalize_drive_key(&v.root_path.to_string_lossy()) == key
            || normalize_drive_key(&v.short_name) == key
    })
}

/// Resolves real OS disk capacity `(used_bytes, total_bytes)` for `This PC` and mounted drive
/// rows so top-level drive bars show real capacity usage (not a misleading `100.0%` warning),
/// while subdirectories and files return `None` to keep showing `% of Parent`.
pub(super) fn resolve_node_capacity(
    target: Option<&DiskScanTarget>,
    tree: &DiskTree,
    volumes: &[VolumeInfo],
    node_id: NodeId,
    node_name: &str,
    node_parent: Option<NodeId>,
) -> Option<(u64, u64)> {
    let root_id = tree.root;
    if tree.is_virtual_multi_root {
        if node_id == root_id {
            let mut total_used = 0u64;
            let mut total_cap = 0u64;
            for child_id in tree.children(root_id) {
                if let Some(child) = tree.get(child_id)
                    && let Some(vol) = find_volume_by_label(volumes, &child.name)
                    && vol.total_bytes > 0
                {
                    total_used = total_used.saturating_add(vol.used_bytes());
                    total_cap = total_cap.saturating_add(vol.total_bytes);
                }
            }
            return (total_cap > 0).then_some((total_used, total_cap));
        }
        if node_parent == Some(root_id) {
            let vol = find_volume_by_label(volumes, node_name)?;
            return (vol.total_bytes > 0).then_some((vol.used_bytes(), vol.total_bytes));
        }
        return None;
    }

    if node_id == root_id {
        if let Some(DiskScanTarget::Volume(target_vol)) = target {
            let vol = find_volume_by_label(volumes, &target_vol.root_path.to_string_lossy())
                .unwrap_or(target_vol);
            return (vol.total_bytes > 0).then_some((vol.used_bytes(), vol.total_bytes));
        }
        if let Some(vol) = find_volume_by_label(volumes, &tree.root_path.to_string_lossy()) {
            return (vol.total_bytes > 0).then_some((vol.used_bytes(), vol.total_bytes));
        }
    }

    None
}

pub(super) fn tree_has_volume_capacity_columns(
    target: Option<&DiskScanTarget>,
    tree: &DiskTree,
    volumes: &[VolumeInfo],
) -> bool {
    let Some(root) = tree.get(tree.root) else {
        return false;
    };
    resolve_node_capacity(target, tree, volumes, tree.root, &root.name, root.parent).is_some()
}

fn render_tree_rows(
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
    let is_multi_root = tree.is_virtual_multi_root;
    let root_id = tree.root;
    let volumes = &ws.volumes;
    let scan_target = da.target.as_ref();
    let show_volume_cols = tree_has_volume_capacity_columns(scan_target, tree, volumes);

    range
        .filter_map(|ix| {
            let row = *da.visible_rows.get(ix)?;
            let node = tree.get(row.id)?;
            let node_id = row.id;
            let is_selected = selected == Some(node_id);
            let indent_px = f32::from(row.depth.min(18)) * 16.0;
            let is_denied = node.is_access_denied();
            let is_symlink = node.is_symlink();
            let is_dir = node.is_dir();
            let disk_capacity =
                resolve_node_capacity(scan_target, tree, volumes, node_id, &node.name, node.parent);
            let is_single_vol_root =
                !is_multi_root && node_id == root_id && disk_capacity.is_some();

            let (icon_el, icon_color) = if is_multi_root && node_id == root_id {
                (Icon::new(LucideIcon::Monitor), p.accent_primary)
            } else if (is_multi_root && node.parent == Some(root_id)) || is_single_vol_root {
                (Icon::new(LucideIcon::HardDrive), p.accent_primary)
            } else if is_denied {
                (Icon::new(LucideIcon::Lock), p.status_error)
            } else if is_symlink {
                (Icon::new(LucideIcon::Link), p.status_info)
            } else if is_dir {
                if row.is_expanded {
                    (Icon::new(LucideIcon::FolderOpen), p.accent_primary)
                } else {
                    (Icon::new(LucideIcon::Folder), p.accent_primary)
                }
            } else {
                (Icon::new(LucideIcon::File), p.text_secondary)
            };

            let name_ss = SharedString::new(Arc::clone(&node.name));
            let (pct, bar_hex, free_label, capacity_label, has_capacity): (
                f32,
                u32,
                SharedString,
                SharedString,
                bool,
            ) = if let Some((used_bytes, total_bytes)) = disk_capacity {
                let frac = (used_bytes as f64 / total_bytes as f64).clamp(0.0, 1.0) as f32;
                let free_bytes = total_bytes.saturating_sub(used_bytes);
                (
                    frac * 100.0,
                    usage_bar_color(frac, p),
                    format_size(free_bytes, unit).into(),
                    format_size(total_bytes, unit).into(),
                    true,
                )
            } else {
                let parent_pct = row.percent_of_parent;
                let hex = if node_id == root_id {
                    p.accent_primary
                } else if parent_pct >= 60.0 {
                    p.status_warning
                } else {
                    p.accent_primary
                };
                (parent_pct, hex, "—".into(), "—".into(), false)
            };
            let pct_label: SharedString = format!("{pct:.1}%").into();
            let size_label: SharedString = format_size(node.logical_size, unit).into();
            let alloc_label: SharedString = format_size(node.allocated_size, unit).into();
            let items_label: SharedString = if is_dir {
                format_count(node.total_items()).into()
            } else {
                "—".into()
            };
            let mod_label: SharedString = format_timestamp(node.modified_ts).into();
            let is_hidden = node.is_hidden_or_system();

            let row_bg = if is_selected {
                soft_tint(p.accent_primary, if p.is_dark { 0.18 } else { 0.14 })
            } else {
                gpui_kit::transparent_black()
            };

            Some(
                h_flex()
                    .id(("da-row", ix))
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .px_2()
                    .items_center()
                    .bg(row_bg)
                    .border_b_1()
                    .border_color(p.border_cut())
                    .cursor_pointer()
                    .hover(move |s| if is_selected { s } else { s.bg(p.hover_bg()) })
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.set_disk_list_hovered(Some(node_id), cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if this.register_disk_node_click(node_id, event.click_count) {
                                if is_dir && row.has_children {
                                    this.toggle_disk_node_expand(node_id, cx);
                                    this.set_disk_treemap_root(node_id, cx);
                                } else {
                                    this.reveal_disk_node_in_explorer(node_id, window, cx);
                                }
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
                    // Name column with indentation & chevron
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(px(180.))
                            .px_1p5()
                            .gap_1()
                            .items_center()
                            .overflow_hidden()
                            .child(div().w(px(indent_px)).flex_shrink_0())
                            .child(if row.has_children {
                                div()
                                    .id(("da-exp", ix))
                                    .w(px(16.))
                                    .h(px(16.))
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(3.))
                                    .text_color(solid(p.text_muted))
                                    .hover(move |s| {
                                        s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary))
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_disk_node_expand(node_id, cx);
                                        }),
                                    )
                                    .child(
                                        Icon::new(if row.is_expanded {
                                            LucideIcon::ChevronDown
                                        } else {
                                            LucideIcon::ChevronRight
                                        })
                                        .xsmall(),
                                    )
                                    .into_any_element()
                            } else {
                                div().w(px(16.)).flex_shrink_0().into_any_element()
                            })
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .child(icon_el.xsmall().text_color(solid(icon_color))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .when(is_dir, |d| d.font_medium())
                                    .text_color(if is_denied {
                                        solid(p.status_error)
                                    } else if is_hidden {
                                        solid(p.text_muted)
                                    } else {
                                        solid(p.text_primary)
                                    })
                                    .child(name_ss),
                            )
                            .when(is_denied, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1()
                                        .rounded(px(3.))
                                        .bg(soft_tint(p.status_error, 0.14))
                                        .text_size(px(10.5))
                                        .text_color(solid(p.status_error))
                                        .child("Denied"),
                                )
                            }),
                    )
                    // Usage / % horizontal bar
                    .child(
                        h_flex()
                            .w(px(120.))
                            .flex_shrink_0()
                            .px_1p5()
                            .gap_1p5()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(6.))
                                    .rounded(px(2.))
                                    .bg(solid(p.bg_elevated))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative((pct / 100.0).clamp(0.0, 1.0)))
                                            .bg(solid(bar_hex)),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(38.))
                                    .flex_shrink_0()
                                    .text_right()
                                    .text_size(px(11.5))
                                    .text_color(solid(p.text_secondary))
                                    .child(pct_label),
                            ),
                    )
                    // Total Size
                    .child(
                        div()
                            .w(px(92.))
                            .flex_shrink_0()
                            .px_1p5()
                            .text_right()
                            .text_xs()
                            .font_medium()
                            .text_color(solid(p.text_primary))
                            .child(size_label),
                    )
                    // Allocated Size
                    .child(
                        div()
                            .w(px(92.))
                            .flex_shrink_0()
                            .px_1p5()
                            .text_right()
                            .text_xs()
                            .text_color(solid(p.text_secondary))
                            .child(alloc_label),
                    )
                    // Free Space & Capacity (shown when scanning This PC or a mounted volume)
                    .when(show_volume_cols, |el| {
                        el.child(
                            div()
                                .w(px(92.))
                                .flex_shrink_0()
                                .px_1p5()
                                .text_right()
                                .text_xs()
                                .when(has_capacity, |d| d.font_medium())
                                .text_color(if has_capacity {
                                    solid(p.text_primary)
                                } else {
                                    solid(p.text_muted)
                                })
                                .child(free_label),
                        )
                        .child(
                            div()
                                .w(px(92.))
                                .flex_shrink_0()
                                .px_1p5()
                                .text_right()
                                .text_xs()
                                .text_color(if has_capacity {
                                    solid(p.text_secondary)
                                } else {
                                    solid(p.text_muted)
                                })
                                .child(capacity_label),
                        )
                    })
                    // Items
                    .child(
                        div()
                            .w(px(84.))
                            .flex_shrink_0()
                            .px_1p5()
                            .text_right()
                            .text_xs()
                            .text_color(solid(p.text_muted))
                            .child(items_label),
                    )
                    // Modified
                    .child(
                        div()
                            .w(px(124.))
                            .flex_shrink_0()
                            .px_1p5()
                            .text_right()
                            .text_xs()
                            .text_color(solid(p.text_muted))
                            .child(mod_label),
                    ),
            )
        })
        .collect()
}
