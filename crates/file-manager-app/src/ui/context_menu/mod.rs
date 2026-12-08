//! Context menu target routing and shared interfaces.

use std::path::PathBuf;

use file_manager_core::{
    CustomScript, FileEntry, GroupBy, KnownFolder, KnownFolderKind, Location, PaneSide,
    SidebarSection, VolumeInfo,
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

use crate::theme::{RADIUS_CONTROL, RADIUS_ROW, soft_tint, solid};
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
        ContextMenuTarget::Entry { side, entry } => build_entry_rows(ws, side, entry),
        ContextMenuTarget::PaneBackground { side, directory } => {
            build_background_rows(ws, side, directory)
        }
        ContextMenuTarget::KnownFolder(folder) => build_known_folder_rows(ws, folder),
        ContextMenuTarget::Volume(vol) => build_volume_rows(ws, vol),
        ContextMenuTarget::SidebarSection(section) => build_sidebar_section_rows(ws, section),
        ContextMenuTarget::SidebarBackground => vec![MenuRow::Item {
            id: "ctx-sb-bg-customize",
            label: "Customize Sidebar...".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Settings),
            danger: false,
            action: MenuAction::OpenSidebarSettings,
        }],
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
                rows.push(MenuRow::Item {
                    id: "ctx-da-reveal",
                    label: "Open in File Manager".into(),
                    shortcut: None,
                    icon: MenuIcon::Lucide(LucideIcon::FolderOpen),
                    danger: false,
                    action: MenuAction::DiskRevealInExplorer(*node_id),
                });
                if !*is_dir {
                    rows.push(MenuRow::Item {
                        id: "ctx-da-open",
                        label: "Open File".into(),
                        shortcut: None,
                        icon: MenuIcon::Lucide(LucideIcon::ExternalLink),
                        danger: false,
                        action: MenuAction::DiskOpenItem(*node_id),
                    });
                    if let Some(local_path) = path {
                        rows.push(MenuRow::Item {
                            id: "ctx-da-open-with",
                            label: "Open With...".into(),
                            shortcut: None,
                            icon: MenuIcon::Lucide(LucideIcon::LayoutGrid),
                            danger: false,
                            action: MenuAction::OpenWith(local_path.clone()),
                        });
                    }
                }
            }
            if *can_zoom_in {
                rows.push(MenuRow::Item {
                    id: "ctx-da-zoom-in",
                    label: "Zoom In Treemap".into(),
                    shortcut: None,
                    icon: MenuIcon::Lucide(LucideIcon::LayoutGrid),
                    danger: false,
                    action: MenuAction::DiskZoomIn(*node_id),
                });
            }
            if *can_zoom_out {
                rows.push(MenuRow::Item {
                    id: "ctx-da-zoom-out",
                    label: "Zoom Out Treemap".into(),
                    shortcut: None,
                    icon: MenuIcon::Lucide(LucideIcon::ArrowUp),
                    danger: false,
                    action: MenuAction::DiskZoomOut,
                });
            }
            if *is_dir && let Some(dir_path) = path {
                rows.push(MenuRow::Item {
                    id: "ctx-da-scan-folder",
                    label: "Scan This Folder Only".into(),
                    shortcut: None,
                    icon: MenuIcon::Lucide(LucideIcon::HardDrive),
                    danger: false,
                    action: MenuAction::AnalyzeDiskTarget(DiskScanTarget::Folder(dir_path.clone())),
                });
            }
            if let Some(local_path) = path {
                if !rows.is_empty() {
                    rows.push(MenuRow::Separator);
                }
                rows.push(MenuRow::Item {
                    id: "ctx-da-copy-path",
                    label: "Copy Path".into(),
                    shortcut: None,
                    icon: MenuIcon::Lucide(LucideIcon::Copy),
                    danger: false,
                    action: MenuAction::CopyPath(local_path.display().to_string()),
                });
                let term_dir = if *is_dir {
                    local_path.clone()
                } else {
                    local_path
                        .parent()
                        .map(std::path::Path::to_path_buf)
                        .unwrap_or_else(|| local_path.clone())
                };
                rows.push(MenuRow::Item {
                    id: "ctx-da-terminal",
                    label: "Open Terminal Here".into(),
                    shortcut: None,
                    icon: MenuIcon::Lucide(LucideIcon::Terminal),
                    danger: false,
                    action: MenuAction::OpenTerminal(term_dir),
                });
                rows.push(MenuRow::Item {
                    id: "ctx-da-win-explorer",
                    label: if cfg!(target_os = "windows") {
                        "Reveal in Windows Explorer"
                    } else {
                        "Reveal in File Manager"
                    }
                    .into(),
                    shortcut: None,
                    icon: MenuIcon::Lucide(LucideIcon::Folder),
                    danger: false,
                    action: MenuAction::RevealInWindowsExplorer(local_path.clone()),
                });
                if cfg!(target_os = "windows") {
                    rows.push(MenuRow::Item {
                        id: "ctx-da-props",
                        label: "Properties".into(),
                        shortcut: None,
                        icon: MenuIcon::Lucide(LucideIcon::Settings),
                        danger: false,
                        action: MenuAction::ShowProperties(local_path.clone()),
                    });
                }
            }
            if *can_delete {
                if !rows.is_empty() {
                    rows.push(MenuRow::Separator);
                }
                rows.push(MenuRow::Item {
                    id: "ctx-da-trash",
                    label: if cfg!(target_os = "windows") {
                        "Move to Recycle Bin"
                    } else {
                        "Move to Trash"
                    }
                    .into(),
                    shortcut: Some("Del"),
                    icon: MenuIcon::Kit(IconName::Delete),
                    danger: true,
                    action: MenuAction::DiskPromptTrash(*node_id),
                });
                rows.push(MenuRow::Item {
                    id: "ctx-da-perm-delete",
                    label: "Delete Permanently...".into(),
                    shortcut: Some("Shift+Del"),
                    icon: MenuIcon::Lucide(LucideIcon::TriangleAlert),
                    danger: true,
                    action: MenuAction::DiskPromptPermanentDelete(*node_id),
                });
            }
            rows
        }
    }
}
