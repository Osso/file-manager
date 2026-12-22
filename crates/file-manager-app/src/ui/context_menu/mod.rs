//! Context menu target routing and shared interfaces.

use std::path::PathBuf;
use std::rc::Rc;

use file_manager_core::{
    FileEntry, GroupBy, KnownFolder, KnownFolderKind, Location, SidebarSection, VolumeInfo,
};
use file_manager_disk::{DiskScanTarget, NodeId};
use gpui_kit::{
    Context, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point,
    SharedString, Window,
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
mod disk;
mod entry;
mod keys;
mod render;
mod sidebar;
mod types;

use action::execute_action;
use background::{build_background_rows, build_group_rows};
use disk::build_disk_node_rows;
use entry::build_entry_rows;
use keys::first_item_row;
pub use render::render_context_menu;
use sidebar::{
    build_known_folder_rows, build_sidebar_folder_rows, build_sidebar_section_rows,
    build_volume_rows,
};
use types::{
    ClipboardAction, DiskAction, ItemAction, MenuAction, MenuIcon, MenuRow, SidebarAction,
};
pub use types::{ContextMenuState, ContextMenuTarget};

/// The row `Workspace::open_context_menu` highlights first: the first item row of
/// the rows built for `target` (the same rows the render builds).
pub(crate) fn initial_menu_highlight(ws: &Workspace, target: &ContextMenuTarget) -> Option<usize> {
    first_item_row(&build_rows(ws, target))
}

fn build_rows(ws: &Workspace, target: &ContextMenuTarget) -> Vec<MenuRow> {
    match target {
        ContextMenuTarget::Entry { entry } => build_entry_rows(ws, entry),
        ContextMenuTarget::PaneBackground { directory } => build_background_rows(ws, directory),
        ContextMenuTarget::KnownFolder(folder) => build_known_folder_rows(folder),
        ContextMenuTarget::PinnedFolder(path) => build_sidebar_folder_rows(path, true),
        ContextMenuTarget::BookmarkFolder(path) => build_sidebar_folder_rows(path, false),
        ContextMenuTarget::Volume(vol) => build_volume_rows(vol),
        ContextMenuTarget::SidebarSection(section) => build_sidebar_section_rows(ws, section),
        ContextMenuTarget::GroupBy => build_group_rows(ws),
        ContextMenuTarget::SidebarBackground => vec![MenuRow::item(
            "ctx-sb-bg-customize",
            "Customize Sidebar...",
            LucideIcon::Settings,
            MenuAction::Sidebar(SidebarAction::OpenSidebarSettings),
        )],
        ContextMenuTarget::DiskNode {
            node_id,
            path,
            is_dir,
            can_zoom_in,
            can_zoom_out,
            can_delete,
        } => build_disk_node_rows(
            *node_id,
            path.as_deref(),
            *is_dir,
            [*can_zoom_in, *can_zoom_out],
            *can_delete,
        ),
    }
}
