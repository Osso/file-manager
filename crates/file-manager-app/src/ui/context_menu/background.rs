//! File pane background context menu rows.

use super::*;

/// The groupings, with a check mark on the one in effect.
pub(super) fn build_group_rows(ws: &Workspace) -> Vec<MenuRow> {
    let current = ws.active_tab().map(|t| t.model.pane.group_by);
    [
        ("group-none", "No Grouping", GroupBy::None),
        ("group-type", "Type", GroupBy::Type),
        ("group-date", "Date Modified", GroupBy::DateModified),
    ]
    .map(|(id, label, group_by)| {
        let icon = MenuIcon::Check(current == Some(group_by));
        MenuRow::item(id, label, icon, MenuAction::SetGroupBy(group_by))
    })
    .into()
}

pub(super) fn build_background_rows(ws: &Workspace, directory: &std::path::Path) -> Vec<MenuRow> {
    vec![
        MenuRow::item(
            "ctx-bg-paste",
            "Paste",
            LucideIcon::Clipboard,
            MenuAction::Clipboard(ClipboardAction::PasteInto(directory.to_path_buf())),
        )
        .shortcut_of("paste"),
        MenuRow::item(
            "ctx-bg-paste-symlink",
            "Paste as Symlink",
            LucideIcon::Link,
            MenuAction::Clipboard(ClipboardAction::PasteAsSymlink(directory.to_path_buf())),
        ),
        MenuRow::item(
            "ctx-bg-paste-hardlink",
            "Paste as Hardlink",
            LucideIcon::Link,
            MenuAction::Clipboard(ClipboardAction::PasteAsHardlink(directory.to_path_buf())),
        ),
        MenuRow::Separator,
        MenuRow::item(
            "ctx-bg-group-cycle",
            match ws
                .active_tab()
                .map(|t| t.model.pane.group_by)
                .unwrap_or(GroupBy::None)
            {
                GroupBy::None => "Group By: Type",
                GroupBy::Type => "Group By: Date Modified",
                GroupBy::DateModified => "Group By: None",
            },
            LucideIcon::List,
            MenuAction::SetGroupBy(
                match ws
                    .active_tab()
                    .map(|t| t.model.pane.group_by)
                    .unwrap_or(GroupBy::None)
                {
                    GroupBy::None => GroupBy::Type,
                    GroupBy::Type => GroupBy::DateModified,
                    GroupBy::DateModified => GroupBy::None,
                },
            ),
        ),
        MenuRow::Separator,
        MenuRow::item(
            "ctx-bg-new-folder",
            "New Folder",
            LucideIcon::FolderPlus,
            MenuAction::Item(ItemAction::NewFolder(directory.to_path_buf())),
        )
        .shortcut_of("new_folder"),
        MenuRow::item(
            "ctx-bg-new-file",
            "New File",
            LucideIcon::FilePlus,
            MenuAction::Item(ItemAction::NewFile(directory.to_path_buf())),
        ),
        MenuRow::Separator,
        MenuRow::item(
            "ctx-bg-refresh",
            "Refresh",
            LucideIcon::RefreshCw,
            MenuAction::RefreshPane,
        )
        .shortcut_of("refresh"),
        MenuRow::item(
            "ctx-bg-copy-path",
            "Copy Folder Path",
            LucideIcon::Copy,
            MenuAction::Clipboard(ClipboardAction::CopyPaths([directory.to_path_buf()].into())),
        ),
        MenuRow::item(
            "ctx-bg-terminal",
            "Open Terminal Here",
            LucideIcon::Terminal,
            MenuAction::OpenTerminal(directory.to_path_buf()),
        ),
        MenuRow::item(
            "ctx-bg-analyze",
            "Analyze Folder Space",
            LucideIcon::HardDrive,
            MenuAction::AnalyzeDiskTarget(DiskScanTarget::Folder(directory.to_path_buf())),
        ),
        MenuRow::item(
            "ctx-bg-pin",
            "Pin Current Folder",
            LucideIcon::Pin,
            MenuAction::Sidebar(SidebarAction::PinFolder(directory.to_path_buf())),
        ),
    ]
}
