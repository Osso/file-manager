//! Virtualized tree table and volume capacity columns.

use super::*;
use crate::ui::pressable;
use file_manager_disk::FileNode;
use gpui_kit::Role;
use gpui_widgets::{OwnPress as _, dp};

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
        tree_has_volume_capacity_columns(da.tree_target.as_ref(), tree, &ws.volumes)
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

type HeaderColumn = (
    &'static str,
    &'static str,
    DiskSortColumn,
    Option<f32>,
    bool,
);

/// The sortable columns before Free Space and Capacity: id, title, sort key, fixed width (the
/// name column takes the rest) and right alignment.
const LEADING_COLUMNS: [HeaderColumn; 4] = [
    ("da-hdr-name", "Name", DiskSortColumn::Name, None, false),
    (
        "da-hdr-pct",
        "Usage / %",
        DiskSortColumn::PercentOfParent,
        Some(120.),
        false,
    ),
    (
        "da-hdr-size",
        "Total Size",
        DiskSortColumn::LogicalSize,
        Some(92.),
        true,
    ),
    (
        "da-hdr-alloc",
        "Allocated",
        DiskSortColumn::AllocatedSize,
        Some(92.),
        true,
    ),
];

/// The sortable columns after Free Space and Capacity.
const TRAILING_COLUMNS: [HeaderColumn; 2] = [
    (
        "da-hdr-items",
        "Items",
        DiskSortColumn::ItemCount,
        Some(84.),
        true,
    ),
    (
        "da-hdr-mod",
        "Modified",
        DiskSortColumn::Modified,
        Some(124.),
        true,
    ),
];

fn render_tree_header(
    sort: DiskSortSpec,
    show_volume_cols: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let mut sortable = |(id, label, col, fixed_width, align_right)| {
        let cell = TreeHeaderCell {
            id,
            label,
            col,
            fixed_width,
            align_right,
        };
        tree_header_cell(cell, sort, p, cx).into_any_element()
    };
    let leading = LEADING_COLUMNS.map(&mut sortable);
    let trailing = TRAILING_COLUMNS.map(&mut sortable);

    h_flex()
        .w_full()
        .h(px(30.))
        .px_2()
        .flex_shrink_0()
        .items_center()
        .bg(p.elevated_bg())
        .border_b_1()
        .border_color(p.border_cut())
        .children(leading)
        .when(show_volume_cols, |el| {
            el.child(col_hdr_static("Free Space", Some(92.), true, p))
                .child(col_hdr_static("Capacity", Some(92.), true, p))
        })
        .children(trailing)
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
    let col = cell.col;
    let is_active = sort.column == col;
    let text = if is_active {
        p.text_primary
    } else {
        p.text_secondary
    };
    let base = div()
        .id(cell.id)
        .role(Role::ColumnHeader)
        .aria_label(cell.label)
        .h_full()
        .px_1p5()
        .flex()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .text_xs()
        .font_semibold()
        .text_color(solid(text))
        .hover(move |s| s.text_color(solid(p.text_primary)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_disk_sort_column(col, cx);
        }));

    let aligned = size_header_cell(base, cell.fixed_width, cell.align_right);
    let arrow = if sort.descending {
        IconName::ArrowDown
    } else {
        IconName::ArrowUp
    };
    aligned
        .child(cell.label)
        .when(is_active, |el| el.child(Icon::new(arrow).xsmall()))
}

/// A fixed width, or the rest of the row with a 180 px floor; then the alignment.
fn size_header_cell(
    cell: gpui_kit::Stateful<Div>,
    fixed_width: Option<f32>,
    align_right: bool,
) -> gpui_kit::Stateful<Div> {
    let sized = match fixed_width {
        Some(w) => cell.w(col_width(w)).flex_shrink_0(),
        None => cell.flex_1().min_w(col_width(180.)),
    };
    if align_right {
        sized.justify_end()
    } else {
        sized.justify_start()
    }
}

/// Finds the volume mounted at `mount_point` (a drive row name or a scan root path).
fn find_volume_at<'a>(volumes: &'a [VolumeInfo], mount_point: &str) -> Option<&'a VolumeInfo> {
    let mount_point = std::path::Path::new(mount_point.trim());
    volumes.iter().find(|v| v.root_path == mount_point)
}

/// Resolves real OS disk capacity `(used_bytes, total_bytes)` for All Drives and mounted drive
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
            return all_drives_capacity(tree, volumes);
        }
        if node_parent != Some(root_id) {
            return None;
        }
        return find_volume_at(volumes, node_name).and_then(volume_capacity);
    }
    if node_id != root_id {
        return None;
    }
    let vol = match target {
        Some(DiskScanTarget::Volume(target_vol)) => {
            find_volume_at(volumes, &target_vol.root_path.to_string_lossy()).unwrap_or(target_vol)
        }
        _ => find_volume_at(volumes, &tree.root_path.to_string_lossy())?,
    };
    volume_capacity(vol)
}

/// `(used_bytes, total_bytes)` of a volume whose size is known.
fn volume_capacity(vol: &VolumeInfo) -> Option<(u64, u64)> {
    (vol.total_bytes > 0).then_some((vol.used_bytes(), vol.total_bytes))
}

/// The All Drives row: the capacities of the drives it holds, added up.
fn all_drives_capacity(tree: &DiskTree, volumes: &[VolumeInfo]) -> Option<(u64, u64)> {
    let (used, total) = tree
        .children(tree.root)
        .filter_map(|child_id| tree.get(child_id))
        .filter_map(|child| find_volume_at(volumes, &child.name).and_then(volume_capacity))
        .fold((0u64, 0u64), |(used, total), (vol_used, vol_total)| {
            (
                used.saturating_add(vol_used),
                total.saturating_add(vol_total),
            )
        });
    (total > 0).then_some((used, total))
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

/// What every row of one tree draw shares.
struct TreeRowContext<'a> {
    tree: &'a DiskTree,
    volumes: &'a [VolumeInfo],
    scan_target: Option<&'a DiskScanTarget>,
    selected: Option<NodeId>,
    show_volume_cols: bool,
    unit: SizeUnit,
    p: Palette,
}

fn render_tree_rows(
    ws: &mut Workspace,
    range: Range<usize>,
    cx: &mut Context<Workspace>,
) -> Vec<impl IntoElement + use<>> {
    let da = &ws.disk_analyzer;
    let Some(tree) = &da.tree else {
        return Vec::new();
    };
    // What the tree on screen is a scan of: during a rescan of another target, `target`
    // is already the new one.
    let scan_target = da.tree_target.as_ref();
    let rows = TreeRowContext {
        tree,
        volumes: &ws.volumes,
        scan_target,
        selected: da.selected_node,
        show_volume_cols: tree_has_volume_capacity_columns(scan_target, tree, &ws.volumes),
        unit: ws.settings.size_unit,
        p: ws.palette(),
    };
    range
        .filter_map(|ix| {
            let row = *da.visible_rows.get(ix)?;
            let node = tree.get(row.id)?;
            Some(render_tree_row(&rows, ix, row, node, cx))
        })
        .collect()
}

impl TreeRowContext<'_> {
    /// The drive capacity a row shows, for All Drives, its drives and a scanned volume root.
    fn capacity(&self, node_id: NodeId, node: &FileNode) -> Option<(u64, u64)> {
        let (target, volumes) = (self.scan_target, self.volumes);
        resolve_node_capacity(target, self.tree, volumes, node_id, &node.name, node.parent)
    }
}

/// Row `ix`: name, usage bar, sizes, the drive columns when shown, item count and date.
fn render_tree_row(
    rows: &TreeRowContext,
    ix: usize,
    row: VisibleRow,
    node: &FileNode,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<Div> {
    let TreeRowContext { tree, unit, p, .. } = *rows;
    let node_id = row.id;
    let is_selected = rows.selected == Some(node_id);
    let disk_capacity = rows.capacity(node_id, node);
    let is_root = node_id == tree.root;
    let usage = tree_row_usage(disk_capacity, row.percent_of_parent, is_root, unit, p);
    let (pct, bar_hex, ..) = usage;
    let usage_cell = render_usage_cell(pct, bar_hex, format!("{pct:.1}%").into(), p);
    let name_cell = render_tree_name_cell(ix, row, node, tree, disk_capacity.is_some(), p, cx);
    disk_node_row(
        ("da-row", ix),
        node_id,
        SharedString::new(Arc::clone(&node.name)),
        is_selected,
        Workspace::activate_disk_node,
        p,
        cx,
    )
    .hover(move |s| if is_selected { s } else { s.bg(p.hover_bg()) })
    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
        if *hovered {
            this.set_disk_list_hovered(Some(node_id), cx);
        }
    }))
    .child(name_cell)
    .child(usage_cell)
    .children(size_cells(node, unit, p))
    // Free Space & Capacity (shown when scanning All Drives or a mounted volume)
    .when(rows.show_volume_cols, |el| {
        el.children(volume_cells(usage, p))
    })
    .children(count_and_date_cells(node, p))
}

/// Total Size and Allocated.
fn size_cells(node: &FileNode, unit: SizeUnit, p: Palette) -> [Div; 2] {
    let size_label: SharedString = format_size(node.logical_size, unit).into();
    let alloc_label: SharedString = format_size(node.allocated_size, unit).into();
    [
        num_cell(92., p.text_primary, size_label).font_medium(),
        num_cell(92., p.text_secondary, alloc_label),
    ]
}

/// Free Space and Capacity: muted dashes on rows that are not a drive.
fn volume_cells(usage: TreeRowUsage, p: Palette) -> [Div; 2] {
    let (_, _, free_label, capacity_label, has_capacity) = usage;
    let (free_color, capacity_color) = if has_capacity {
        (p.text_primary, p.text_secondary)
    } else {
        (p.text_muted, p.text_muted)
    };
    [
        num_cell(92., free_color, free_label).when(has_capacity, |d| d.font_medium()),
        num_cell(92., capacity_color, capacity_label),
    ]
}

/// Items (a dash for files) and Modified.
fn count_and_date_cells(node: &FileNode, p: Palette) -> [Div; 2] {
    let items_label: SharedString = if node.is_dir() {
        format_count(node.total_items()).into()
    } else {
        "—".into()
    };
    let mod_label: SharedString = format_timestamp(node.modified_ts).into();
    [
        num_cell(84., p.text_muted, items_label),
        num_cell(124., p.text_muted, mod_label),
    ]
}

/// A table row for `node_id`: tinted when selected; a click selects the node, a double-click
/// runs `open` on it, and a right-click opens its context menu.
pub(super) fn disk_node_row(
    id: (&'static str, usize),
    node_id: NodeId,
    name: SharedString,
    is_selected: bool,
    open: fn(&mut Workspace, NodeId, &mut Window, &mut Context<Workspace>),
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<Div> {
    h_flex()
        .id(id)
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
        .border_color(p.border_cut())
        .cursor_pointer()
        .map(|el| {
            pressable(
                el,
                Role::ListBoxOption,
                name,
                cx,
                move |this, event, window, cx| {
                    if this.register_disk_node_click(node_id, event.click_count) {
                        open(this, node_id, window, cx);
                    } else {
                        this.select_disk_node(node_id, false, cx);
                    }
                },
            )
        })
        .aria_selected(is_selected)
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_disk_node_context_menu(node_id, event.position, cx);
            }),
        )
}

/// Root text size at the default font size (15 px + 0.5) and the Normal interface size.
const DEFAULT_REM_PX: f32 = 15.5;

/// A column width given in pixels at the default text size; it grows and shrinks with the
/// text (font size and interface size), so sizes, counts and dates keep fitting.
pub(super) fn col_width(px_at_default: f32) -> Rems {
    rems(px_at_default / DEFAULT_REM_PX)
}

/// Fixed-width, single-line text cell of a table row.
pub(super) fn cell(width: f32, color: u32, text: SharedString) -> Div {
    div()
        .w(col_width(width))
        .flex_shrink_0()
        .whitespace_nowrap()
        .px_1p5()
        .text_xs()
        .text_color(solid(color))
        .child(text)
}

/// [`cell`], right-aligned: sizes, counts, dates.
pub(super) fn num_cell(width: f32, color: u32, text: SharedString) -> Div {
    cell(width, color, text).text_right()
}

/// Usage bar plus its percentage label.
fn render_usage_cell(pct: f32, bar_hex: u32, pct_label: SharedString, p: Palette) -> Div {
    h_flex()
        .w(col_width(120.))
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
                .w(col_width(46.))
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_right()
                .text_size(px(11.5))
                .text_color(solid(p.text_secondary))
                .child(pct_label),
        )
}

const LARGE_PORTION_WARNING_PERCENT: f32 = 60.0;

type TreeRowUsage = (f32, u32, SharedString, SharedString, bool);

fn tree_row_usage(
    disk_capacity: Option<(u64, u64)>,
    parent_pct: f32,
    is_root: bool,
    unit: SizeUnit,
    p: Palette,
) -> TreeRowUsage {
    if let Some((used_bytes, total_bytes)) = disk_capacity {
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
        let hex = if is_root {
            p.accent_primary
        } else if parent_pct >= LARGE_PORTION_WARNING_PERCENT {
            p.status_warning
        } else {
            p.accent_primary
        };
        (parent_pct, hex, "—".into(), "—".into(), false)
    }
}

const MAX_TREE_INDENT_DEPTH: u16 = 18;
const TREE_INDENT_PER_LEVEL: f32 = 16.0;

/// The icon of a tree row and its colour: a screen for the All Drives root, a drive for each
/// drive (or a scanned volume root), then a lock, link, folder or file.
fn tree_node_icon(
    row: VisibleRow,
    node: &FileNode,
    tree: &DiskTree,
    has_capacity: bool,
    p: Palette,
) -> (LucideIcon, u32) {
    let is_multi_root = tree.is_virtual_multi_root;
    let is_root = row.id == tree.root;
    if is_multi_root && is_root {
        (LucideIcon::Monitor, p.accent_primary)
    } else if (is_multi_root && node.parent == Some(tree.root)) || (is_root && has_capacity) {
        (LucideIcon::HardDrive, p.accent_primary)
    } else if node.is_access_denied() {
        (LucideIcon::Lock, p.status_error)
    } else if node.is_symlink() {
        (LucideIcon::Link, p.status_info)
    } else if node.is_dir() && row.is_expanded {
        (LucideIcon::FolderOpen, p.accent_primary)
    } else if node.is_dir() {
        (LucideIcon::Folder, p.accent_primary)
    } else {
        (LucideIcon::File, p.text_secondary)
    }
}

/// The expand/collapse chevron of a row with children; an empty slot of the same width otherwise.
fn render_tree_expander(
    ix: usize,
    row: VisibleRow,
    cx: &mut Context<Workspace>,
) -> gpui_kit::AnyElement {
    if !row.has_children {
        return div().w(dp(16.)).flex_shrink_0().into_any_element();
    }
    let node_id = row.id;
    Button::new(("da-exp", ix))
        .w(dp(16.))
        .h(dp(16.))
        .tooltip(if row.is_expanded {
            "Collapse"
        } else {
            "Expand"
        })
        .ghost()
        .icon(
            Icon::new(if row.is_expanded {
                LucideIcon::ChevronDown
            } else {
                LucideIcon::ChevronRight
            })
            .xsmall(),
        )
        .own_press()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_disk_node_expand(node_id, cx);
        }))
        .into_any_element()
}

fn render_tree_name_cell(
    ix: usize,
    row: VisibleRow,
    node: &FileNode,
    tree: &DiskTree,
    has_capacity: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let indent_px = f32::from(row.depth.min(MAX_TREE_INDENT_DEPTH)) * TREE_INDENT_PER_LEVEL;
    let is_denied = node.is_access_denied();
    let is_dir = node.is_dir();
    let (icon, icon_color) = tree_node_icon(row, node, tree, has_capacity, p);

    let name_ss = SharedString::new(Arc::clone(&node.name));
    h_flex()
        .flex_1()
        .min_w(col_width(180.))
        .px_1p5()
        .gap_1()
        .items_center()
        .overflow_hidden()
        .child(div().w(px(indent_px)).flex_shrink_0())
        .child(render_tree_expander(ix, row, cx))
        .child(
            div()
                .flex_shrink_0()
                .child(Icon::new(icon).xsmall().text_color(solid(icon_color))),
        )
        .child(
            crate::ui::file_name_label(name_ss)
                .flex_1()
                .min_w_0()
                .text_xs()
                .when(is_dir, |d| d.font_medium())
                .text_color(solid(tree_name_color(node, p))),
        )
        .when(is_denied, |el| el.child(not_read_badge(p)))
}

/// Red for an item the scan could not read, muted for a hidden one.
fn tree_name_color(node: &FileNode, p: Palette) -> u32 {
    if node.is_access_denied() {
        p.status_error
    } else if node.is_hidden() {
        p.text_muted
    } else {
        p.text_primary
    }
}

/// The tag of a folder the scan could not read.
fn not_read_badge(p: Palette) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .px_1()
        .rounded(px(3.))
        .bg(soft_tint(p.status_error, 0.14))
        .text_size(px(10.5))
        .text_color(solid(p.status_error))
        .child("Not read")
}
