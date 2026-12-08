//! Disk space analyzer workspace view.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use file_manager_core::{PaneSide, SizeUnit, VolumeInfo};
use file_manager_disk::{
    DiskScanProgress, DiskScanTarget, DiskSortColumn, DiskSortSpec, DiskTree, ExtensionStat,
    NodeId, TREEMAP_LEGEND_ITEMS, TreemapLayout, VisibleRow, color_for_extension,
};
use gpui_kit::{
    BorderStyle, Bounds, ContentMask, Context, Entity, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Size as GpuiSize,
    Subscription, TextAlign, TextRun, UniformListScrollHandle, Window,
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
    px, relative, uniform_list,
};

use crate::theme::{
    Palette, RADIUS_CONTROL, RADIUS_ROW, crisp_resize_handle_appearance, format_size,
    format_timestamp, full_hit_input, soft_tint, solid, usage_bar_color,
};
use crate::ui::workspace::Workspace;

const ROW_HEIGHT: f32 = 28.0;

mod state;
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
use tree::{render_tree_table, resolve_node_capacity};
mod treemap;
use treemap::render_treemap_pane;
mod top_files;
use top_files::render_top_files_view;
mod extensions;
use extensions::{col_hdr_static, render_extensions_view};
mod summary;
use summary::{format_count, render_summary_footer};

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
pub fn render_disk_analyzer(
    ws: &Workspace,
    _side: PaneSide,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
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
        let err_msg: SharedString = err.clone().into();
        return v_flex()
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
            .into_any_element();
    }

    if da.tree.is_none() {
        return render_empty_state(ws, p, cx).into_any_element();
    }

    match da.active_tab {
        DiskAnalyzerTab::Tree => {
            if da.show_treemap {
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
                    .into_any_element()
            } else {
                render_tree_table(ws, p, cx).into_any_element()
            }
        }
        DiskAnalyzerTab::TopFiles => render_top_files_view(ws, p, cx).into_any_element(),
        DiskAnalyzerTab::Extensions => render_extensions_view(ws, p, cx).into_any_element(),
    }
}

fn render_empty_state(ws: &Workspace, p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    let scanning = ws.disk_analyzer.scanning;
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2p5()
        .px_6()
        .child(
            div()
                .w(px(44.))
                .h(px(44.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_ROW))
                .bg(soft_tint(p.accent_primary, 0.12))
                .child(
                    Icon::new(LucideIcon::HardDrive)
                        .large()
                        .text_color(solid(p.accent_primary)),
                ),
        )
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child(if scanning {
                    "Analyzing disk usage..."
                } else {
                    "Analyze disk space across drives or folders"
                }),
        )
        .child(
            div()
                .max_w(px(440.))
                .text_center()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child(if scanning {
                    "Reading folder hierarchy and computing real disk sizes."
                } else {
                    "Select a drive above, scan all fixed drives, or pick any folder to visualize storage with an interactive Treemap."
                }),
        )
        .when(!scanning, |el| {
            el.child(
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
                    ),
            )
        })
}

fn format_parent_prefix(parent: &str) -> String {
    let sep = if cfg!(target_os = "windows") {
        '\\'
    } else {
        '/'
    };
    let trimmed = parent.trim_end_matches(['\\', '/']);
    let with_sep = if trimmed.is_empty() {
        sep.to_string()
    } else {
        format!("{trimmed}{sep}")
    };

    if with_sep.chars().count() <= 54 {
        return with_sep;
    }

    let parts: Vec<&str> = trimmed
        .split(['\\', '/'])
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() <= 4 {
        return with_sep;
    }

    let head = if parent.starts_with('/') {
        format!("/{}/{}/", parts[0], parts[1])
    } else {
        format!("{}{sep}{}{sep}", parts[0], parts[1])
    };
    let tail_a = parts[parts.len() - 2];
    let tail_b = parts[parts.len() - 1];
    format!("{head}…{sep}{tail_a}{sep}{tail_b}{sep}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use file_manager_core::DriveKind;
    use file_manager_disk::{NodeFlags, ScanEngineKind};

    fn sample_volume(letter: &str, total_gb: u64, free_gb: u64) -> VolumeInfo {
        let gb = 1_000_000_000u64;
        VolumeInfo {
            root_path: PathBuf::from(format!("{letter}:\\")),
            short_name: format!("{letter}:"),
            label: format!("Disk {letter}"),
            file_system: "NTFS".to_string(),
            kind: DriveKind::Fixed,
            total_bytes: total_gb * gb,
            free_bytes: free_gb * gb,
        }
    }

    #[test]
    fn resolve_node_capacity_multi_root_sums_scanned_drives_and_skips_subfolders() {
        let mut tree = DiskTree::new_root("This PC", PathBuf::new(), true, ScanEngineKind::Hybrid);
        let c_id = tree.add_node(tree.root, "C:\\", 0, 0, 0, NodeFlags::DIR);
        let e_id = tree.add_node(tree.root, "E:\\", 0, 0, 0, NodeFlags::DIR);
        let users_id = tree.add_node(c_id, "Users", 0, 0, 0, NodeFlags::DIR);

        let volumes = vec![
            sample_volume("C", 1000, 600),  // 400 GB used / 1000 GB total
            sample_volume("E", 2000, 1200), // 800 GB used / 2000 GB total
            sample_volume("Z", 500, 100),   // not in tree — must not inflate This PC total
        ];
        let target = DiskScanTarget::AllFixedDrives;

        // `This PC` sums only the scanned drives in the tree (C + E = 1200 / 3000 GB).
        assert!(tree_has_volume_capacity_columns(
            Some(&target),
            &tree,
            &volumes,
        ));
        assert_eq!(
            resolve_node_capacity(Some(&target), &tree, &volumes, tree.root, "This PC", None,),
            Some((1_200_000_000_000, 3_000_000_000_000))
        );

        // Drive rows match their OS volume capacity.
        assert_eq!(
            resolve_node_capacity(
                Some(&target),
                &tree,
                &volumes,
                c_id,
                "C:\\",
                Some(tree.root),
            ),
            Some((400_000_000_000, 1_000_000_000_000))
        );
        assert_eq!(
            resolve_node_capacity(
                Some(&target),
                &tree,
                &volumes,
                e_id,
                "E:\\",
                Some(tree.root),
            ),
            Some((800_000_000_000, 2_000_000_000_000))
        );

        // Subfolders return None so they continue showing `% of Parent`.
        assert_eq!(
            resolve_node_capacity(
                Some(&target),
                &tree,
                &volumes,
                users_id,
                "Users",
                Some(c_id),
            ),
            None
        );
    }

    #[test]
    fn resolve_node_capacity_single_volume_root_uses_live_volume_and_skips_folders() {
        let stale_c = sample_volume("C", 1000, 500);
        let live_c = sample_volume("C", 1000, 620); // 380 GB used / 1000 GB total
        let volumes = vec![live_c.clone()];

        let mut vol_tree = DiskTree::new_root(
            "C:\\",
            PathBuf::from("C:\\"),
            false,
            ScanEngineKind::NtfsMft,
        );
        let games_id = vol_tree.add_node(vol_tree.root, "Games", 0, 0, 0, NodeFlags::DIR);
        let vol_target = DiskScanTarget::Volume(stale_c);

        // Root prefers live OS volume capacity over stale scan-time snapshot.
        assert_eq!(
            resolve_node_capacity(
                Some(&vol_target),
                &vol_tree,
                &volumes,
                vol_tree.root,
                "C:\\",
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
        let folder_tree = DiskTree::new_root(
            "Projects",
            PathBuf::from("C:\\Users\\demo\\Projects"),
            false,
            ScanEngineKind::ParallelWalk,
        );
        let folder_target = DiskScanTarget::Folder(PathBuf::from("C:\\Users\\demo\\Projects"));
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
    fn is_deletable_disk_path_blocks_filesystem_roots_and_allows_children() {
        assert!(!is_deletable_disk_path(std::path::Path::new("/")));
        assert!(is_deletable_disk_path(std::path::Path::new(
            "/home/demo/big.iso"
        )));
        #[cfg(target_os = "windows")]
        {
            assert!(!is_deletable_disk_path(std::path::Path::new(r"C:\")));
            assert!(!is_deletable_disk_path(std::path::Path::new(r"D:\")));
            assert!(is_deletable_disk_path(std::path::Path::new(
                r"C:\Games\LargeAsset.pak"
            )));
        }
    }
}
