//! Context menu target routing and shared interfaces.

use std::path::PathBuf;

use file_manager_core::{
    CustomScript, FileEntry, GroupBy, KnownFolder, KnownFolderKind, Location, SidebarSection,
    VolumeInfo,
};
use file_manager_disk::{DiskScanTarget, NodeId};
use gpui_kit::{
    Context, MouseButton, MouseDownEvent, Pixels, Point, SharedString, Window,
    assets::IconName as LucideIcon,
    component::{Icon, IconName, Sizable as _, h_flex, v_flex},
    div,
    prelude::*,
    px,
};

use crate::theme::{soft_tint, solid};
use crate::ui::modals::SettingsCategory;
use crate::ui::workspace::Workspace;

mod action;
mod background;
mod entry;
mod render;
mod sidebar;
mod types;

use action::execute_action;
use background::build_background_rows;
use entry::build_entry_rows;
pub use render::render_context_menu;
use sidebar::{build_known_folder_rows, build_sidebar_section_rows, build_volume_rows};
pub use types::{ContextMenuState, ContextMenuTarget};
use types::{MenuAction, MenuIcon, MenuRow};

fn build_rows(ws: &Workspace, target: &ContextMenuTarget) -> Vec<MenuRow> {
    match target {
        ContextMenuTarget::Entry { entry } => build_entry_rows(ws, entry),
        ContextMenuTarget::PaneBackground { directory } => build_background_rows(ws, directory),
        ContextMenuTarget::KnownFolder(folder) => build_known_folder_rows(ws, folder),
        ContextMenuTarget::Volume(vol) => build_volume_rows(ws, vol),
        ContextMenuTarget::SidebarSection(section) => build_sidebar_section_rows(ws, section),
        ContextMenuTarget::SidebarBackground => vec![MenuRow::item(
            "ctx-sb-bg-customize",
            "Customize Sidebar...",
            LucideIcon::Settings,
            MenuAction::OpenSidebarSettings,
        )],
        ContextMenuTarget::DiskNode {
            node_id,
            path,
            is_dir,
            can_zoom_in,
            can_zoom_out,
            can_delete,
        } => {
            let mut rows = Vec::new();
            if path.is_some() {
                rows.push(MenuRow::item(
                    "ctx-da-reveal",
                    "Open in File Manager",
                    LucideIcon::FolderOpen,
                    MenuAction::DiskRevealInFileManager(*node_id),
                ));
                if !*is_dir {
                    rows.push(MenuRow::item(
                        "ctx-da-open",
                        "Open File",
                        LucideIcon::ExternalLink,
                        MenuAction::DiskOpenItem(*node_id),
                    ));
                    if let Some(local_path) = path {
                        rows.push(MenuRow::item(
                            "ctx-da-open-with",
                            "Open With...",
                            LucideIcon::LayoutGrid,
                            MenuAction::OpenWith(local_path.clone()),
                        ));
                    }
                }
            }
            if *can_zoom_in {
                rows.push(MenuRow::item(
                    "ctx-da-zoom-in",
                    "Zoom In Treemap",
                    LucideIcon::LayoutGrid,
                    MenuAction::DiskZoomIn(*node_id),
                ));
            }
            if *can_zoom_out {
                rows.push(MenuRow::item(
                    "ctx-da-zoom-out",
                    "Zoom Out Treemap",
                    LucideIcon::ArrowUp,
                    MenuAction::DiskZoomOut,
                ));
            }
            if *is_dir && let Some(dir_path) = path {
                rows.push(MenuRow::item(
                    "ctx-da-scan-folder",
                    "Scan This Folder Only",
                    LucideIcon::HardDrive,
                    MenuAction::AnalyzeDiskTarget(DiskScanTarget::Folder(dir_path.clone())),
                ));
            }
            if let Some(local_path) = path {
                if !rows.is_empty() {
                    rows.push(MenuRow::Separator);
                }
                rows.push(MenuRow::item(
                    "ctx-da-copy-path",
                    "Copy Path",
                    LucideIcon::Copy,
                    MenuAction::CopyPath(local_path.display().to_string()),
                ));
                let term_dir = if *is_dir {
                    local_path.clone()
                } else {
                    local_path
                        .parent()
                        .map(std::path::Path::to_path_buf)
                        .unwrap_or_else(|| local_path.clone())
                };
                rows.push(MenuRow::item(
                    "ctx-da-terminal",
                    "Open Terminal Here",
                    LucideIcon::Terminal,
                    MenuAction::OpenTerminal(term_dir),
                ));
                rows.push(MenuRow::item(
                    "ctx-da-reveal",
                    "Reveal in File Manager",
                    LucideIcon::Folder,
                    MenuAction::RevealInFileManager(local_path.clone()),
                ));
            }
            if *can_delete {
                if !rows.is_empty() {
                    rows.push(MenuRow::Separator);
                }
                rows.push(
                    MenuRow::item(
                        "ctx-da-trash",
                        "Move to Trash",
                        IconName::Delete,
                        MenuAction::DiskPromptTrash(*node_id),
                    )
                    .shortcut("Del")
                    .danger(),
                );
                rows.push(
                    MenuRow::item(
                        "ctx-da-perm-delete",
                        "Delete Permanently...",
                        LucideIcon::TriangleAlert,
                        MenuAction::DiskPromptPermanentDelete(*node_id),
                    )
                    .shortcut("Shift+Del")
                    .danger(),
                );
            }
            rows
        }
    }
}
