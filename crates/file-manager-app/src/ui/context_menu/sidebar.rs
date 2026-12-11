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
            MenuAction::Clipboard(ClipboardAction::CopyPath(folder.path.display().to_string())),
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
    if vol.root_path != std::path::Path::new("/") {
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
