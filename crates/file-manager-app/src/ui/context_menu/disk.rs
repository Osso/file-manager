//! Disk analyzer treemap and tree node context menu rows.

use std::path::Path;

use super::*;

pub(super) fn build_disk_node_rows(
    node_id: NodeId,
    path: Option<&Path>,
    is_dir: bool,
    [can_zoom_in, can_zoom_out]: [bool; 2],
    can_delete: bool,
) -> Vec<MenuRow> {
    let mut rows = Vec::new();
    if path.is_some() {
        rows.push(MenuRow::item(
            "ctx-da-reveal",
            "Open in File Manager",
            LucideIcon::FolderOpen,
            MenuAction::DiskRevealInFileManager(node_id),
        ));
    }
    if let Some(file) = path.filter(|_| !is_dir) {
        rows.push(MenuRow::item(
            "ctx-da-open",
            "Open File",
            LucideIcon::ExternalLink,
            MenuAction::DiskOpenItem(node_id),
        ));
        rows.push(MenuRow::item(
            "ctx-da-open-with",
            "Open With...",
            LucideIcon::LayoutGrid,
            MenuAction::OpenWith(file.to_path_buf()),
        ));
    }
    if can_zoom_in {
        rows.push(MenuRow::item(
            "ctx-da-zoom-in",
            "Zoom In Treemap",
            LucideIcon::LayoutGrid,
            MenuAction::DiskZoomIn(node_id),
        ));
    }
    if can_zoom_out {
        rows.push(MenuRow::item(
            "ctx-da-zoom-out",
            "Zoom Out Treemap",
            LucideIcon::ArrowUp,
            MenuAction::DiskZoomOut,
        ));
    }
    if let Some(dir) = path.filter(|_| is_dir) {
        rows.push(MenuRow::item(
            "ctx-da-scan-folder",
            "Scan This Folder Only",
            LucideIcon::HardDrive,
            MenuAction::AnalyzeDiskTarget(DiskScanTarget::Folder(dir.to_path_buf())),
        ));
    }
    if let Some(path) = path {
        if !rows.is_empty() {
            rows.push(MenuRow::Separator);
        }
        rows.push(MenuRow::item(
            "ctx-da-copy-path",
            "Copy Path",
            LucideIcon::Copy,
            MenuAction::CopyPath(path.display().to_string()),
        ));
        // The terminal launcher opens a file's parent folder.
        rows.push(MenuRow::item(
            "ctx-da-terminal",
            "Open Terminal Here",
            LucideIcon::Terminal,
            MenuAction::OpenTerminal(path.to_path_buf()),
        ));
        rows.push(MenuRow::item(
            "ctx-da-reveal",
            "Reveal in File Manager",
            LucideIcon::Folder,
            MenuAction::RevealInFileManager(path.to_path_buf()),
        ));
    }
    if can_delete {
        if !rows.is_empty() {
            rows.push(MenuRow::Separator);
        }
        rows.push(
            MenuRow::item(
                "ctx-da-trash",
                "Move to Trash",
                IconName::Delete,
                MenuAction::DiskPromptTrash(node_id),
            )
            .shortcut("Del")
            .danger(),
        );
        rows.push(
            MenuRow::item(
                "ctx-da-perm-delete",
                "Delete Permanently...",
                LucideIcon::TriangleAlert,
                MenuAction::DiskPromptPermanentDelete(node_id),
            )
            .shortcut("Shift+Del")
            .danger(),
        );
    }
    rows
}
