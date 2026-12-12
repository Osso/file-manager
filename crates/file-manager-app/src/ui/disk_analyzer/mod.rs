//! Disk space analyzer workspace view.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use file_manager_core::{SizeUnit, VolumeInfo};
use file_manager_disk::{
    DiskScanProgress, DiskScanTarget, DiskSortColumn, DiskSortSpec, DiskTree, ExtensionStat,
    NodeId, TREEMAP_LEGEND_ITEMS, TreemapLayout, VisibleRow, color_for_extension, disk_modified,
};
use gpui_kit::{
    BorderStyle, Bounds, ContentMask, Context, Div, Entity, FontWeight, MouseButton,
    MouseDownEvent, MouseMoveEvent, PaintQuad, Pixels, Point, Rems, ShapedLine, SharedString,
    Size as GpuiSize, Subscription, TextAlign, TextRun, UniformListScrollHandle, Window,
    assets::IconName as LucideIcon,
    canvas,
    component::{
        Disableable, Icon, IconName, Sizable, Size, StyledExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        resizable::{resizable_panel, v_resizable},
        v_flex,
    },
    div, fill, outline, point,
    prelude::*,
    px, relative, rems, uniform_list,
};

use crate::theme::{
    Palette, crisp_resize_handle_appearance, format_size, format_timestamp, full_hit_input,
    soft_tint, solid, usage_bar_color,
};
use crate::ui::workspace::Workspace;
use file_manager_core::{count_noun, format_count};
use gpui_kit::component::ActiveTheme as _;

const ROW_HEIGHT: f32 = 28.0;

mod scan_views;
mod state;
pub(crate) use scan_views::{PreparedScan, ViewInputs};
pub(crate) use state::DiskViewChange;
pub use state::{DiskAnalyzerState, DiskAnalyzerTab, DiskTrashConfirm, is_deletable_disk_path};
mod toolbar;
use toolbar::{render_scan_progress_bar, render_target_toolbar};
mod actions;
use actions::render_subtab_action_bar;
mod trash;
use trash::render_trash_confirm_bar;
mod tree;
#[cfg(test)]
use tree::tree_has_volume_capacity_columns;
use tree::{cell, col_width, disk_node_row, num_cell, render_tree_table, resolve_node_capacity};
mod treemap;
use treemap::render_treemap_pane;
mod top_files;
use top_files::render_top_files_view;
mod extensions;
use extensions::{col_hdr_static, render_extensions_view};
mod summary;
use summary::render_summary_footer;

pub struct ShapedFolderHeader {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub line: ShapedLine,
}

#[derive(Default)]
pub struct TreemapCanvasCache {
    pub tree_version: u64,
    pub root_id: NodeId,
    pub show_hidden: bool,
    pub size_unit: SizeUnit,
    pub palette_key: (bool, u32, u32),
    pub bounds: Bounds<Pixels>,
    pub origin: Point<Pixels>,
    pub width: f32,
    pub height: f32,
    pub layout: TreemapLayout,
    pub shaped_headers: Vec<ShapedFolderHeader>,
}

/// Renders the complete built-in Disk Space Analyzer tool inside an explorer pane.
pub fn render_disk_analyzer(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = ws.palette();
    let da = &ws.disk_analyzer;
    let unit = ws.settings.size_unit;

    v_flex()
        .id("disk-analyzer-root")
        .size_full()
        .bg(p.canvas_bg())
        .overflow_hidden()
        .child(render_target_toolbar(ws, p, cx))
        .when(da.scanning, |el| {
            el.child(render_scan_progress_bar(ws, p, unit))
        })
        .when(da.tree.is_some(), |el| {
            el.child(render_subtab_action_bar(ws, p, cx))
        })
        .when_some(da.confirm_trash.clone(), |el, confirm| {
            el.child(render_trash_confirm_bar(confirm, da.trashing, p, unit, cx))
        })
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(render_main_body(ws, p, cx)),
        )
        .when(da.tree.is_some(), |el| {
            el.child(render_summary_footer(ws, p, unit, cx))
        })
}

fn render_main_body(ws: &Workspace, p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    let da = &ws.disk_analyzer;

    if let Some(err) = &da.error
        && da.tree.is_none()
        && !da.scanning
    {
        return render_scan_failed(err, p, cx).into_any_element();
    }

    if da.tree.is_none() {
        return render_empty_state(ws, p, cx).into_any_element();
    }

    match da.active_tab {
        DiskAnalyzerTab::Tree if da.show_treemap => {
            render_tree_and_treemap(ws, p, cx).into_any_element()
        }
        DiskAnalyzerTab::Tree => render_tree_table(ws, p, cx).into_any_element(),
        DiskAnalyzerTab::TopFiles => render_top_files_view(ws, p, cx).into_any_element(),
        DiskAnalyzerTab::Extensions => render_extensions_view(ws, p, cx).into_any_element(),
    }
}

/// "Scan failed", the error, and Retry Scan.
fn render_scan_failed(err: &str, p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    let err_msg: SharedString = err.to_string().into();
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .px_6()
        .child(
            Icon::new(LucideIcon::TriangleAlert)
                .large()
                .text_color(solid(p.status_error)),
        )
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child("Scan failed"),
        )
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child(err_msg),
        )
        .child(
            Button::new("da-retry-err")
                .with_size(Size::Small)
                .primary()
                .label("Retry Scan")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.rescan_disk_analyzer(cx);
                })),
        )
}

/// The tree table above the treemap, split by a draggable divider.
fn render_tree_and_treemap(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    v_resizable("da-tree-treemap-split")
        .with_handle_appearance(crisp_resize_handle_appearance(p))
        .child(
            resizable_panel()
                .size(px(360.))
                .size_range(px(160.)..px(1400.))
                .child(render_tree_table(ws, p, cx)),
        )
        .child(
            resizable_panel()
                .size_range(px(160.)..px(1200.))
                .child(render_treemap_pane(ws, p, cx)),
        )
}

fn render_empty_state(ws: &Workspace, p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    let scanning = ws.disk_analyzer.scanning;
    let (title, detail) = if scanning {
        (
            "Analyzing disk usage...",
            "Reading folder hierarchy and computing real disk sizes.",
        )
    } else {
        (
            "Analyze disk space across drives or folders",
            "Select a drive above, scan all fixed drives, or pick any folder to visualize storage with an interactive Treemap.",
        )
    };
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2p5()
        .px_6()
        .child(drive_badge(p, cx))
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child(title),
        )
        .child(
            div()
                .max_w(px(440.))
                .text_center()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child(detail),
        )
        .when(!scanning, |el| el.child(render_scan_choices(cx)))
}

/// The hard drive icon on an accent-tinted square.
fn drive_badge(p: Palette, cx: &gpui_kit::App) -> impl IntoElement {
    div()
        .w(px(44.))
        .h(px(44.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius_lg)
        .bg(soft_tint(p.accent_primary, 0.12))
        .child(
            Icon::new(LucideIcon::HardDrive)
                .large()
                .text_color(solid(p.accent_primary)),
        )
}

/// Scan All Drives and Pick Folder...
fn render_scan_choices(cx: &mut Context<Workspace>) -> impl IntoElement {
    h_flex()
        .pt_1()
        .gap_2()
        .items_center()
        .child(
            Button::new("da-empty-all")
                .with_size(Size::Small)
                .primary()
                .icon(LucideIcon::Monitor)
                .label("Scan All Drives")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.start_disk_scan(DiskScanTarget::AllFixedDrives, cx);
                })),
        )
        .child(
            Button::new("da-empty-folder")
                .with_size(Size::Small)
                .outline()
                .icon(LucideIcon::FolderOpen)
                .label("Pick Folder...")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pick_disk_analyzer_folder(cx);
                })),
        )
}

fn format_parent_prefix(parent: &str) -> String {
    let trimmed = parent.trim_end_matches('/');
    let with_sep = format!("{trimmed}/");
    if with_sep.chars().count() <= 54 {
        return with_sep;
    }
    let parts: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 4 {
        return with_sep;
    }
    let root = if parent.starts_with('/') { "/" } else { "" };
    let [first, second, .., tail_a, tail_b] = parts[..] else {
        return with_sep;
    };
    format!("{root}{first}/{second}/…/{tail_a}/{tail_b}/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use file_manager_core::DriveKind;
    use file_manager_disk::NodeFlags;

    fn sample_volume(root: &str, total_gb: u64, free_gb: u64) -> VolumeInfo {
        let gb = 1_000_000_000u64;
        VolumeInfo {
            root_path: PathBuf::from(root),
            short_name: root.to_string(),
            label: format!("Disk {root}"),
            file_system: "ext4".to_string(),
            kind: DriveKind::Fixed,
            total_bytes: total_gb * gb,
            free_bytes: free_gb * gb,
            can_unmount: true,
        }
    }

    #[test]
    fn resolve_node_capacity_multi_root_sums_scanned_drives_and_skips_subfolders() {
        let mut tree = DiskTree::new_root("All Drives", PathBuf::new(), true);
        let c_id = tree.add_node(tree.root, "/", 0, 0, 0, NodeFlags::DIR);
        let e_id = tree.add_node(tree.root, "/mnt/data", 0, 0, 0, NodeFlags::DIR);
        let users_id = tree.add_node(c_id, "home", 0, 0, 0, NodeFlags::DIR);

        let volumes = vec![
            sample_volume("/", 1000, 600),          // 400 GB used / 1000 GB total
            sample_volume("/mnt/data", 2000, 1200), // 800 GB used / 2000 GB total
            sample_volume("/mnt/usb", 500, 100), // not in tree — must not inflate All Drives total
        ];
        let target = DiskScanTarget::AllFixedDrives;

        // All Drives sums only the scanned drives in the tree (/ + /mnt/data = 1200 / 3000 GB).
        assert!(tree_has_volume_capacity_columns(
            Some(&target),
            &tree,
            &volumes,
        ));
        assert_eq!(
            resolve_node_capacity(
                Some(&target),
                &tree,
                &volumes,
                tree.root,
                "All Drives",
                None,
            ),
            Some((1_200_000_000_000, 3_000_000_000_000))
        );

        // Drive rows match their OS volume capacity.
        assert_eq!(
            resolve_node_capacity(Some(&target), &tree, &volumes, c_id, "/", Some(tree.root),),
            Some((400_000_000_000, 1_000_000_000_000))
        );
        assert_eq!(
            resolve_node_capacity(
                Some(&target),
                &tree,
                &volumes,
                e_id,
                "/mnt/data",
                Some(tree.root),
            ),
            Some((800_000_000_000, 2_000_000_000_000))
        );

        // Paths of nodes under a drive row start at that drive's mount point.
        let docs_id = tree.add_node(e_id, "docs", 0, 0, 0, NodeFlags::DIR);
        assert_eq!(tree.full_path(users_id), Some(PathBuf::from("/home")));
        assert_eq!(
            tree.full_path(docs_id),
            Some(PathBuf::from("/mnt/data/docs"))
        );

        // Subfolders return None so they continue showing `% of Parent`.
        assert_eq!(
            resolve_node_capacity(Some(&target), &tree, &volumes, users_id, "home", Some(c_id),),
            None
        );
    }

    #[test]
    fn resolve_node_capacity_single_volume_root_uses_live_volume_and_skips_folders() {
        let stale_c = sample_volume("/", 1000, 500);
        let live_c = sample_volume("/", 1000, 620); // 380 GB used / 1000 GB total
        let volumes = vec![live_c.clone()];

        let mut vol_tree = DiskTree::new_root("/", PathBuf::from("/"), false);
        let games_id = vol_tree.add_node(vol_tree.root, "Games", 0, 0, 0, NodeFlags::DIR);
        let vol_target = DiskScanTarget::Volume(stale_c);

        // Root prefers live OS volume capacity over stale scan-time snapshot.
        assert_eq!(
            resolve_node_capacity(
                Some(&vol_target),
                &vol_tree,
                &volumes,
                vol_tree.root,
                "/",
                None,
            ),
            Some((380_000_000_000, 1_000_000_000_000))
        );
        assert_eq!(
            resolve_node_capacity(
                Some(&vol_target),
                &vol_tree,
                &volumes,
                games_id,
                "Games",
                Some(vol_tree.root),
            ),
            None
        );

        // Arbitrary subfolder scan has no drive capacity override.
        let folder_tree =
            DiskTree::new_root("Projects", PathBuf::from("/home/demo/Projects"), false);
        let folder_target = DiskScanTarget::Folder(PathBuf::from("/home/demo/Projects"));
        assert!(!tree_has_volume_capacity_columns(
            Some(&folder_target),
            &folder_tree,
            &volumes,
        ));
        assert_eq!(
            resolve_node_capacity(
                Some(&folder_target),
                &folder_tree,
                &volumes,
                folder_tree.root,
                "Projects",
                None,
            ),
            None
        );
    }

    #[test]
    fn parent_prefix_keeps_short_paths_and_elides_the_middle_of_long_ones() {
        assert_eq!(format_parent_prefix("/"), "/");
        assert_eq!(format_parent_prefix("/home/demo/"), "/home/demo/");
        assert_eq!(
            format_parent_prefix("/home/demo/Projects/apps/file-manager/crates/disk-analyzer"),
            "/home/demo/…/crates/disk-analyzer/"
        );
    }

    #[test]
    fn is_deletable_disk_path_blocks_volumes_and_allows_items_inside_one() {
        let file = std::env::temp_dir().join(format!("fm-deletable-{}", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let file_ok = is_deletable_disk_path(&file);
        std::fs::remove_file(&file).unwrap();
        assert!(file_ok);
        assert!(!is_deletable_disk_path(std::path::Path::new("/")));
        // A mount point, as an "All Drives" drive row is.
        assert!(!is_deletable_disk_path(std::path::Path::new("/proc")));
        // Gone since the scan: nothing to delete.
        assert!(!is_deletable_disk_path(&file));
    }

    /// A bind mount on the same drive has its parent's device number; it is still a volume.
    /// Runs itself again in a user and mount namespace (`unshare -rm`) that holds the mount.
    #[test]
    fn is_deletable_disk_path_blocks_a_bind_mount_on_the_same_drive() {
        let name = "ui::disk_analyzer::tests::is_deletable_disk_path_blocks_a_bind_mount_on_the_same_drive";
        if let Some(target) = std::env::var_os("FM_BIND_MOUNT_TARGET") {
            assert!(!is_deletable_disk_path(std::path::Path::new(&target)));
            return;
        }
        let dir = std::env::temp_dir().join(format!("fm-bind-{}", std::process::id()));
        let (source, target) = (dir.join("source"), dir.join("target"));
        std::fs::create_dir_all(&source).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        assert!(is_deletable_disk_path(&target), "a plain folder");
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new("unshare")
            .args([
                "-rm",
                "sh",
                "-c",
                r#"mount --bind "$1" "$2" && exec "$3" --exact "$4""#,
                "sh",
            ])
            .arg(&source)
            .arg(&target)
            .arg(&exe)
            .arg(name)
            .env("FM_BIND_MOUNT_TARGET", &target)
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        // A wrong test name runs nothing and still exits 0.
        assert!(
            out.status.success() && log.contains("test result: ok. 1 passed"),
            "{log}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
