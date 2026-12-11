//! File pane background context menu rows.

use super::*;

pub(super) fn build_background_rows(ws: &Workspace, directory: &std::path::Path) -> Vec<MenuRow> {
    let mut rows = vec![
        MenuRow::item(
            "ctx-bg-paste",
            "Paste",
            LucideIcon::Clipboard,
            MenuAction::Clipboard(ClipboardAction::PasteInto(directory.to_path_buf())),
        )
        .shortcut("Ctrl+V"),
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
        .shortcut("Ctrl+Shift+N"),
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
        .shortcut("F5"),
        MenuRow::item(
            "ctx-bg-copy-path",
            "Copy Folder Path",
            LucideIcon::Copy,
            MenuAction::Clipboard(ClipboardAction::CopyPath(directory.display().to_string())),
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
    ];
    let bg_scripts: Vec<CustomScript> = ws
        .all_custom_scripts()
        .into_iter()
        .filter(|s| s.matches_selection(true, false, false, &[]))
        .collect();
    if !bg_scripts.is_empty() {
        rows.push(MenuRow::Separator);
        for script in bg_scripts {
            let label: SharedString = format!("Script: {}", script.name).into();
            rows.push(MenuRow::item(
                "ctx-bg-custom-script",
                label,
                LucideIcon::Terminal,
                MenuAction::RunCustomScript(
                    Box::new(script),
                    directory.to_path_buf(),
                    vec![directory.to_path_buf()],
                ),
            ));
        }
    }
    rows
}
