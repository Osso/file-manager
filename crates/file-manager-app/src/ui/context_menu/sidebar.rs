//! Known folder, volume and sidebar section context menus.

use super::*;

pub(super) fn build_known_folder_rows(ws: &Workspace, folder: &KnownFolder) -> Vec<MenuRow> {
    let loc = Location::local(&folder.path);
    let mut rows = vec![MenuRow::Item {
        id: "ctx-qa-open",
        label: "Open".into(),
        shortcut: None,
        icon: MenuIcon::Lucide(LucideIcon::FolderOpen),
        danger: false,
        action: MenuAction::OpenEntry(loc.clone(), true),
    }];
    if ws.settings.show_tabs {
        rows.push(MenuRow::Item {
            id: "ctx-qa-tab",
            label: "Open in New Tab".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Plus),
            danger: false,
            action: MenuAction::OpenNewTab(loc.clone()),
        });
    }
    rows.extend([
        MenuRow::Item {
            id: "ctx-qa-split",
            label: "Open in Split Pane".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Columns2),
            danger: false,
            action: MenuAction::OpenOppositePane(loc),
        },
        MenuRow::Separator,
        MenuRow::Item {
            id: "ctx-qa-analyze",
            label: "Analyze Folder Space".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::HardDrive),
            danger: false,
            action: MenuAction::AnalyzeDiskTarget(DiskScanTarget::Folder(folder.path.clone())),
        },
        MenuRow::Item {
            id: "ctx-qa-copy-path",
            label: "Copy Path".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Copy),
            danger: false,
            action: MenuAction::CopyPath(folder.path.display().to_string()),
        },
        MenuRow::Item {
            id: "ctx-qa-terminal",
            label: "Open Terminal Here".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Terminal),
            danger: false,
            action: MenuAction::OpenTerminal(folder.path.clone()),
        },
        MenuRow::Separator,
        MenuRow::Item {
            id: "ctx-qa-hide",
            label: "Remove from Quick Access".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::EyeOff),
            danger: true,
            action: MenuAction::HideQuickAccess(folder.kind),
        },
        MenuRow::Item {
            id: "ctx-qa-customize",
            label: "Customize Sidebar...".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Settings),
            danger: false,
            action: MenuAction::OpenSidebarSettings,
        },
    ]);
    rows
}

pub(super) fn build_volume_rows(ws: &Workspace, vol: &VolumeInfo) -> Vec<MenuRow> {
    let loc = Location::local(&vol.root_path);
    let mut rows = vec![MenuRow::Item {
        id: "ctx-vol-open",
        label: "Open Drive".into(),
        shortcut: None,
        icon: MenuIcon::Lucide(LucideIcon::HardDrive),
        danger: false,
        action: MenuAction::OpenEntry(loc.clone(), true),
    }];
    if ws.settings.show_tabs {
        rows.push(MenuRow::Item {
            id: "ctx-vol-tab",
            label: "Open in New Tab".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Plus),
            danger: false,
            action: MenuAction::OpenNewTab(loc.clone()),
        });
    }
    rows.extend([
        MenuRow::Item {
            id: "ctx-vol-split",
            label: "Open in Split Pane".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Columns2),
            danger: false,
            action: MenuAction::OpenOppositePane(loc),
        },
        MenuRow::Separator,
        MenuRow::Item {
            id: "ctx-vol-analyze",
            label: "Analyze Disk Space".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::HardDrive),
            danger: false,
            action: MenuAction::AnalyzeDiskTarget(DiskScanTarget::Volume(vol.clone())),
        },
        MenuRow::Item {
            id: "ctx-vol-terminal",
            label: "Open Terminal Here".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Terminal),
            danger: false,
            action: MenuAction::OpenTerminal(vol.root_path.clone()),
        },
    ]);
    if cfg!(target_os = "windows") {
        rows.push(MenuRow::Item {
            id: "ctx-vol-props",
            label: "Drive Properties".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Settings),
            danger: false,
            action: MenuAction::ShowProperties(vol.root_path.clone()),
        });
    }
    rows.extend([
        MenuRow::Separator,
        MenuRow::Item {
            id: "ctx-vol-customize",
            label: "Customize Sidebar...".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Settings),
            danger: false,
            action: MenuAction::OpenSidebarSettings,
        },
    ]);
    rows
}

pub(super) fn build_sidebar_section_rows(ws: &Workspace, section: &SidebarSection) -> Vec<MenuRow> {
    let collapsed = ws.settings.is_sidebar_section_collapsed(*section);
    vec![
        MenuRow::Item {
            id: "ctx-sb-toggle-collapse",
            label: if collapsed {
                format!("Expand {}", section.label()).into()
            } else {
                format!("Collapse {}", section.label()).into()
            },
            shortcut: None,
            icon: MenuIcon::Lucide(if collapsed {
                LucideIcon::ChevronDown
            } else {
                LucideIcon::ChevronRight
            }),
            danger: false,
            action: MenuAction::ToggleSidebarSectionCollapsed(*section),
        },
        MenuRow::Item {
            id: "ctx-sb-hide-sec",
            label: format!("Hide {}", section.label()).into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::EyeOff),
            danger: false,
            action: MenuAction::HideSidebarSection(*section),
        },
        MenuRow::Separator,
        MenuRow::Item {
            id: "ctx-sb-customize",
            label: "Customize Sidebar...".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Settings),
            danger: false,
            action: MenuAction::OpenSidebarSettings,
        },
    ]
}
