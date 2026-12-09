//! File pane background context menu rows.

use super::*;

pub(super) fn build_background_rows(ws: &Workspace, directory: &std::path::Path) -> Vec<MenuRow> {
    let mut rows = vec![
        MenuRow::Item {
            id: "ctx-bg-paste",
            label: "Paste".into(),
            shortcut: Some("Ctrl+V"),
            icon: MenuIcon::Lucide(LucideIcon::Clipboard),
            danger: false,
            action: MenuAction::PasteInto(directory.to_path_buf()),
        },
        MenuRow::Item {
            id: "ctx-bg-paste-symlink",
            label: "Paste as Symlink".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Link),
            danger: false,
            action: MenuAction::PasteAsSymlink(directory.to_path_buf()),
        },
        MenuRow::Item {
            id: "ctx-bg-paste-hardlink",
            label: "Paste as Hardlink".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Link),
            danger: false,
            action: MenuAction::PasteAsHardlink(directory.to_path_buf()),
        },
        MenuRow::Separator,
        MenuRow::Item {
            id: "ctx-bg-group-cycle",
            label: match ws
                .active_tab()
                .map(|t| t.model.pane.group_by)
                .unwrap_or(GroupBy::None)
            {
                GroupBy::None => "Group By: Type",
                GroupBy::Type => "Group By: Date Modified",
                GroupBy::DateModified => "Group By: None",
            }
            .into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::List),
            danger: false,
            action: MenuAction::SetGroupBy(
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
        },
        MenuRow::Separator,
        MenuRow::Item {
            id: "ctx-bg-new-folder",
            label: "New Folder".into(),
            shortcut: Some("Ctrl+Shift+N"),
            icon: MenuIcon::Lucide(LucideIcon::FolderPlus),
            danger: false,
            action: MenuAction::NewFolder(directory.to_path_buf()),
        },
        MenuRow::Item {
            id: "ctx-bg-new-file",
            label: "New File".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::FilePlus),
            danger: false,
            action: MenuAction::NewFile(directory.to_path_buf()),
        },
        MenuRow::Separator,
        MenuRow::Item {
            id: "ctx-bg-refresh",
            label: "Refresh".into(),
            shortcut: Some("F5"),
            icon: MenuIcon::Lucide(LucideIcon::RefreshCw),
            danger: false,
            action: MenuAction::RefreshPane,
        },
        MenuRow::Item {
            id: "ctx-bg-copy-path",
            label: "Copy Folder Path".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Copy),
            danger: false,
            action: MenuAction::CopyPath(directory.display().to_string()),
        },
        MenuRow::Item {
            id: "ctx-bg-terminal",
            label: "Open Terminal Here".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Terminal),
            danger: false,
            action: MenuAction::OpenTerminal(directory.to_path_buf()),
        },
        MenuRow::Item {
            id: "ctx-bg-analyze",
            label: "Analyze Folder Space".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::HardDrive),
            danger: false,
            action: MenuAction::AnalyzeDiskTarget(DiskScanTarget::Folder(directory.to_path_buf())),
        },
        MenuRow::Item {
            id: "ctx-bg-pin",
            label: "Pin Current Folder".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Pin),
            danger: false,
            action: MenuAction::PinFolder(directory.to_path_buf()),
        },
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
            rows.push(MenuRow::Item {
                id: "ctx-bg-custom-script",
                label,
                shortcut: None,
                icon: MenuIcon::Lucide(LucideIcon::Terminal),
                danger: false,
                action: MenuAction::RunCustomScript(
                    Box::new(script),
                    directory.to_path_buf(),
                    vec![directory.to_path_buf()],
                ),
            });
        }
    }
    rows
}
