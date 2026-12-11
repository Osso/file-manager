//! Known folder, volume and sidebar section context menus.

use super::*;

pub(super) fn build_known_folder_rows(ws: &Workspace, folder: &KnownFolder) -> Vec<MenuRow> {
    let loc = Location::local(&folder.path);
    let mut rows = vec![MenuRow::item(
        "ctx-qa-open",
        "Open",
        LucideIcon::FolderOpen,
        MenuAction::OpenEntry(loc.clone(), true),
    )];
    if ws.settings.show_tabs {
        rows.push(MenuRow::item(
            "ctx-qa-tab",
            "Open in New Tab",
            LucideIcon::Plus,
            MenuAction::OpenNewTab(loc.clone()),
        ));
    }
    rows.extend([
        MenuRow::Separator,
        MenuRow::item(
            "ctx-qa-analyze",
            "Analyze Folder Space",
            LucideIcon::HardDrive,
            MenuAction::AnalyzeDiskTarget(DiskScanTarget::Folder(folder.path.clone())),
        ),
        MenuRow::item(
            "ctx-qa-copy-path",
            "Copy Path",
            LucideIcon::Copy,
            MenuAction::Clipboard(ClipboardAction::CopyPaths(vec![folder.path.clone()])),
        ),
        MenuRow::item(
            "ctx-qa-terminal",
            "Open Terminal Here",
            LucideIcon::Terminal,
            MenuAction::OpenTerminal(folder.path.clone()),
        ),
        MenuRow::Separator,
        MenuRow::item(
            "ctx-qa-hide",
            "Remove from Quick Access",
            LucideIcon::EyeOff,
            MenuAction::Sidebar(SidebarAction::HideQuickAccess(folder.kind)),
        )
        .danger(),
        MenuRow::item(
            "ctx-qa-customize",
            "Customize Sidebar...",
            LucideIcon::Settings,
            MenuAction::Sidebar(SidebarAction::OpenSidebarSettings),
        ),
    ]);
    rows
}

pub(super) fn build_pinned_folder_rows(ws: &Workspace, path: &std::path::Path) -> Vec<MenuRow> {
    build_sidebar_folder_rows(ws.settings.show_tabs, path, true)
}

pub(super) fn build_bookmark_folder_rows(ws: &Workspace, path: &std::path::Path) -> Vec<MenuRow> {
    build_sidebar_folder_rows(ws.settings.show_tabs, path, false)
}

/// Open, new tab/window and Properties for a sidebar folder; pinned folders also unpin.
fn build_sidebar_folder_rows(
    show_tabs: bool,
    path: &std::path::Path,
    pinned: bool,
) -> Vec<MenuRow> {
    let mut rows = open_folder_rows(show_tabs, path);
    rows.push(MenuRow::Separator);
    rows.push(MenuRow::item(
        "ctx-pin-properties",
        "Properties",
        LucideIcon::Info,
        MenuAction::ShowProperties(path.to_path_buf()),
    ));
    if pinned {
        let unpin = SidebarAction::UnpinFolder(path.to_path_buf());
        rows.push(
            MenuRow::item(
                "ctx-pin-unpin",
                "Unpin",
                LucideIcon::PinOff,
                MenuAction::Sidebar(unpin),
            )
            .danger(),
        );
    }
    rows
}

/// Open, Open in New Tab (when tabs show) and Open in New Window for the folder `path`.
fn open_folder_rows(show_tabs: bool, path: &std::path::Path) -> Vec<MenuRow> {
    let loc = Location::local(path);
    let mut rows = vec![MenuRow::item(
        "ctx-pin-open",
        "Open",
        LucideIcon::FolderOpen,
        MenuAction::OpenEntry(loc.clone(), true),
    )];
    if show_tabs {
        rows.push(MenuRow::item(
            "ctx-pin-tab",
            "Open in New Tab",
            LucideIcon::Plus,
            MenuAction::OpenNewTab(loc),
        ));
    }
    rows.push(MenuRow::item(
        "ctx-pin-window",
        "Open in New Window",
        LucideIcon::ExternalLink,
        MenuAction::OpenInNewWindow(path.to_path_buf()),
    ));
    rows
}

pub(super) fn build_volume_rows(ws: &Workspace, vol: &VolumeInfo) -> Vec<MenuRow> {
    let loc = Location::local(&vol.root_path);
    let mut rows = vec![MenuRow::item(
        "ctx-vol-open",
        "Open Drive",
        LucideIcon::HardDrive,
        MenuAction::OpenEntry(loc.clone(), true),
    )];
    if ws.settings.show_tabs {
        rows.push(MenuRow::item(
            "ctx-vol-tab",
            "Open in New Tab",
            LucideIcon::Plus,
            MenuAction::OpenNewTab(loc.clone()),
        ));
    }
    rows.extend([
        MenuRow::Separator,
        MenuRow::item(
            "ctx-vol-analyze",
            "Analyze Disk Space",
            LucideIcon::HardDrive,
            MenuAction::AnalyzeDiskTarget(DiskScanTarget::Volume(vol.clone())),
        ),
        MenuRow::item(
            "ctx-vol-terminal",
            "Open Terminal Here",
            LucideIcon::Terminal,
            MenuAction::OpenTerminal(vol.root_path.clone()),
        ),
    ]);
    if vol.can_unmount {
        rows.extend([
            MenuRow::Separator,
            MenuRow::item(
                "ctx-vol-unmount",
                "Unmount",
                LucideIcon::Eject,
                MenuAction::Sidebar(SidebarAction::UnmountVolume {
                    mount_point: vol.root_path.clone(),
                    eject: false,
                }),
            ),
            MenuRow::item(
                "ctx-vol-eject",
                "Eject (Unmount and Power Off)",
                LucideIcon::PowerOff,
                MenuAction::Sidebar(SidebarAction::UnmountVolume {
                    mount_point: vol.root_path.clone(),
                    eject: true,
                }),
            ),
        ]);
    }
    rows.extend([
        MenuRow::Separator,
        MenuRow::item(
            "ctx-vol-customize",
            "Customize Sidebar...",
            LucideIcon::Settings,
            MenuAction::Sidebar(SidebarAction::OpenSidebarSettings),
        ),
    ]);
    rows
}

pub(super) fn build_sidebar_section_rows(ws: &Workspace, section: &SidebarSection) -> Vec<MenuRow> {
    let collapsed = ws.settings.is_sidebar_section_collapsed(*section);
    vec![
        MenuRow::item(
            "ctx-sb-toggle-collapse",
            if collapsed {
                format!("Expand {}", section.label())
            } else {
                format!("Collapse {}", section.label())
            },
            if collapsed {
                LucideIcon::ChevronDown
            } else {
                LucideIcon::ChevronRight
            },
            MenuAction::Sidebar(SidebarAction::ToggleSidebarSectionCollapsed(*section)),
        ),
        MenuRow::item(
            "ctx-sb-hide-sec",
            format!("Hide {}", section.label()),
            LucideIcon::EyeOff,
            MenuAction::Sidebar(SidebarAction::HideSidebarSection(*section)),
        ),
        MenuRow::Separator,
        MenuRow::item(
            "ctx-sb-customize",
            "Customize Sidebar...",
            LucideIcon::Settings,
            MenuAction::Sidebar(SidebarAction::OpenSidebarSettings),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(rows: &[MenuRow]) -> Vec<String> {
        rows.iter()
            .filter_map(|row| match row {
                MenuRow::Separator => None,
                MenuRow::Item { label, .. } => Some(label.to_string()),
            })
            .collect()
    }

    #[test]
    fn pinned_row_has_unpin_bookmark_row_does_not() {
        let path = std::path::Path::new("/data/projects");
        assert_eq!(
            labels(&build_sidebar_folder_rows(true, path, true)),
            [
                "Open",
                "Open in New Tab",
                "Open in New Window",
                "Properties",
                "Unpin"
            ]
        );
        assert_eq!(
            labels(&build_sidebar_folder_rows(true, path, false)),
            [
                "Open",
                "Open in New Tab",
                "Open in New Window",
                "Properties"
            ]
        );
        assert_eq!(
            labels(&build_sidebar_folder_rows(false, path, true)),
            ["Open", "Open in New Window", "Properties", "Unpin"]
        );
    }
}
