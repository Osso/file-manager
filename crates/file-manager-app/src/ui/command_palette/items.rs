//! Every command the palette offers, built from the current workspace state.

use super::*;

/// Every command, plus one analyzer entry per drive in `volumes` and one unlock entry per
/// locked encrypted drive in `locked_drives`.
pub fn all_palette_items(
    volumes: &[VolumeInfo],
    locked_drives: &[LockedLuksVolume],
) -> Vec<PaletteItem> {
    let mut items = vec![
        PaletteItem {
            category: "Search",
            title: "Global File Search".into(),
            shortcut: Some("Ctrl+K"),
            icon: LucideIcon::Search,
            cmd: PaletteCommand::GlobalSearch,
        },
        PaletteItem {
            category: "Tools",
            title: "Open Disk Space Analyzer".into(),
            shortcut: None,
            icon: LucideIcon::HardDrive,
            cmd: PaletteCommand::Disk(DiskCommand::Open),
        },
        PaletteItem {
            category: "Tools",
            title: "Analyze Active Folder Space".into(),
            shortcut: None,
            icon: LucideIcon::HardDrive,
            cmd: PaletteCommand::Disk(DiskCommand::AnalyzeActiveFolder),
        },
        PaletteItem {
            category: "Tools",
            title: "Analyze Space: All Drives".into(),
            shortcut: None,
            icon: LucideIcon::Monitor,
            cmd: PaletteCommand::Disk(DiskCommand::AnalyzeTarget(DiskScanTarget::AllFixedDrives)),
        },
        PaletteItem {
            category: "Tools",
            title: "Analyze Space: Choose Folder...".into(),
            shortcut: None,
            icon: LucideIcon::FolderOpen,
            cmd: PaletteCommand::Disk(DiskCommand::AnalyzeChosenFolder),
        },
        PaletteItem {
            category: "Tools",
            title: "Bulk Rename (selection or folder)".into(),
            shortcut: Some("Ctrl+Shift+R"),
            icon: LucideIcon::Pencil,
            cmd: PaletteCommand::Selection(SelectionCommand::BulkRename),
        },
        PaletteItem {
            category: "Preview",
            title: "Toggle QuickLook Preview".into(),
            shortcut: Some("Space"),
            icon: LucideIcon::Eye,
            cmd: PaletteCommand::Selection(SelectionCommand::QuickLook),
        },
        PaletteItem {
            category: "Archive",
            title: "Compress Selected Items to ZIP".into(),
            shortcut: None,
            icon: LucideIcon::FileArchive,
            cmd: PaletteCommand::Selection(SelectionCommand::CompressZip),
        },
        PaletteItem {
            category: "Archive",
            title: "Extract Selected Archive Here".into(),
            shortcut: None,
            icon: LucideIcon::FolderOpen,
            cmd: PaletteCommand::Selection(SelectionCommand::ExtractArchive),
        },
        PaletteItem {
            category: "Trash",
            title: "Trash: Restore All".into(),
            shortcut: None,
            icon: LucideIcon::ArchiveRestore,
            cmd: PaletteCommand::RestoreAllTrash,
        },
        PaletteItem {
            category: "Trash",
            title: "Trash: Empty Trash".into(),
            shortcut: None,
            icon: LucideIcon::Trash,
            cmd: PaletteCommand::EmptyTrash,
        },
        PaletteItem {
            category: "View",
            title: "Sort by Name".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::View(ViewCommand::Sort(SortColumn::Name)),
        },
        PaletteItem {
            category: "View",
            title: "Sort by Date Modified".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::View(ViewCommand::Sort(SortColumn::Modified)),
        },
        PaletteItem {
            category: "View",
            title: "Sort by Type".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::View(ViewCommand::Sort(SortColumn::Type)),
        },
        PaletteItem {
            category: "View",
            title: "Sort by Size".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::View(ViewCommand::Sort(SortColumn::Size)),
        },
        PaletteItem {
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by Name".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Disk(DiskCommand::Sort(DiskSortColumn::Name)),
        },
        PaletteItem {
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by Total Size".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Disk(DiskCommand::Sort(DiskSortColumn::LogicalSize)),
        },
        PaletteItem {
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by Allocated".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Disk(DiskCommand::Sort(DiskSortColumn::AllocatedSize)),
        },
        PaletteItem {
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by % of Parent".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Disk(DiskCommand::Sort(DiskSortColumn::PercentOfParent)),
        },
        PaletteItem {
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by Items".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Disk(DiskCommand::Sort(DiskSortColumn::ItemCount)),
        },
        PaletteItem {
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by Modified".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Disk(DiskCommand::Sort(DiskSortColumn::Modified)),
        },
        PaletteItem {
            category: "Disk Analyzer",
            title: "Disk Analyzer: Show / Hide Treemap".into(),
            shortcut: None,
            icon: LucideIcon::LayoutDashboard,
            cmd: PaletteCommand::Disk(DiskCommand::ToggleTreemap),
        },
        PaletteItem {
            category: "Disk Analyzer",
            title: "Disk Analyzer: Only Folders Not Read On / Off".into(),
            shortcut: None,
            icon: LucideIcon::ShieldAlert,
            cmd: PaletteCommand::Disk(DiskCommand::ToggleDeniedOnly),
        },
        PaletteItem {
            category: "Disk Analyzer",
            title: "Disk Analyzer: Clear Filters".into(),
            shortcut: None,
            icon: LucideIcon::FunnelX,
            cmd: PaletteCommand::Disk(DiskCommand::ClearFilters),
        },
        PaletteItem {
            category: "Transfers",
            title: "Transfers: Pause / Resume All".into(),
            shortcut: None,
            icon: LucideIcon::Pause,
            cmd: PaletteCommand::Transfers(TransferCommand::PauseResume),
        },
        PaletteItem {
            category: "Transfers",
            title: "Transfers: Cancel All".into(),
            shortcut: None,
            icon: LucideIcon::CircleX,
            cmd: PaletteCommand::Transfers(TransferCommand::CancelAll),
        },
        PaletteItem {
            category: "Transfers",
            title: "Transfers: Clear Finished".into(),
            shortcut: None,
            icon: LucideIcon::ListX,
            cmd: PaletteCommand::Transfers(TransferCommand::ClearFinished),
        },
        PaletteItem {
            category: "Navigation",
            title: "Open New Tab".into(),
            shortcut: Some("Ctrl+T"),
            icon: LucideIcon::Plus,
            cmd: PaletteCommand::NewTab,
        },
        PaletteItem {
            category: "Navigation",
            title: "Close Current Tab".into(),
            shortcut: Some("Ctrl+W"),
            icon: LucideIcon::X,
            cmd: PaletteCommand::CloseTab,
        },
        PaletteItem {
            category: "Navigation",
            title: "Go to Home Folder".into(),
            shortcut: None,
            icon: LucideIcon::House,
            cmd: PaletteCommand::GoHome,
        },
        PaletteItem {
            category: "Layout",
            title: "Toggle Left Sidebar".into(),
            shortcut: Some("Ctrl+B"),
            icon: LucideIcon::List,
            cmd: PaletteCommand::View(ViewCommand::ToggleSidebar),
        },
        PaletteItem {
            category: "View",
            title: "Toggle Hidden Files".into(),
            shortcut: Some("Ctrl+H"),
            icon: LucideIcon::EyeOff,
            cmd: PaletteCommand::View(ViewCommand::ToggleHidden),
        },
        PaletteItem {
            category: "Layout",
            title: "Toggle Top Tab Bar".into(),
            shortcut: None,
            icon: LucideIcon::LayoutList,
            cmd: PaletteCommand::View(ViewCommand::ToggleTabs),
        },
        PaletteItem {
            category: "App",
            title: "Toggle Restore Tabs & Window on Startup".into(),
            shortcut: None,
            icon: LucideIcon::RefreshCw,
            cmd: PaletteCommand::View(ViewCommand::ToggleRestoreSession),
        },
        PaletteItem {
            category: "View",
            title: "Switch View: Miller Columns".into(),
            shortcut: None,
            icon: LucideIcon::Columns2,
            cmd: PaletteCommand::View(ViewCommand::ViewMode(ViewMode::Columns)),
        },
        PaletteItem {
            category: "View",
            title: "Switch View: Details Table".into(),
            shortcut: None,
            icon: LucideIcon::LayoutList,
            cmd: PaletteCommand::View(ViewCommand::ViewMode(ViewMode::Details)),
        },
        PaletteItem {
            category: "View",
            title: "Switch View: Thumbnail Grid".into(),
            shortcut: None,
            icon: LucideIcon::LayoutGrid,
            cmd: PaletteCommand::View(ViewCommand::ViewMode(ViewMode::Grid)),
        },
        PaletteItem {
            category: "View",
            title: "Switch View: Compact List".into(),
            shortcut: None,
            icon: LucideIcon::List,
            cmd: PaletteCommand::View(ViewCommand::ViewMode(ViewMode::Compact)),
        },
        PaletteItem {
            category: "View",
            title: "Group By: None".into(),
            shortcut: None,
            icon: LucideIcon::Ungroup,
            cmd: PaletteCommand::View(ViewCommand::GroupBy(GroupBy::None)),
        },
        PaletteItem {
            category: "View",
            title: "Group By: Type".into(),
            shortcut: None,
            icon: LucideIcon::Shapes,
            cmd: PaletteCommand::View(ViewCommand::GroupBy(GroupBy::Type)),
        },
        PaletteItem {
            category: "View",
            title: "Group By: Date Modified".into(),
            shortcut: None,
            icon: LucideIcon::CalendarDays,
            cmd: PaletteCommand::View(ViewCommand::GroupBy(GroupBy::DateModified)),
        },
        PaletteItem {
            category: "File",
            title: "Copy Path of Selection".into(),
            shortcut: None,
            icon: LucideIcon::Link,
            cmd: PaletteCommand::Selection(SelectionCommand::CopySelectedPaths),
        },
        PaletteItem {
            category: "File",
            title: "Open Selected Folder in New Tab".into(),
            shortcut: None,
            icon: LucideIcon::Plus,
            cmd: PaletteCommand::Selection(SelectionCommand::OpenSelectedInNewTab),
        },
        PaletteItem {
            category: "File",
            title: "Pin Selected Folder to Sidebar (Favorites)".into(),
            shortcut: None,
            icon: LucideIcon::Pin,
            cmd: PaletteCommand::Selection(SelectionCommand::PinSelectedFolder),
        },
        PaletteItem {
            category: "File",
            title: "Create New Folder".into(),
            shortcut: Some("Ctrl+Shift+N"),
            icon: LucideIcon::FolderPlus,
            cmd: PaletteCommand::InFolder(FolderCommand::NewFolder),
        },
        PaletteItem {
            category: "File",
            title: "Create New Empty File".into(),
            shortcut: None,
            icon: LucideIcon::FilePlus,
            cmd: PaletteCommand::InFolder(FolderCommand::NewFile),
        },
        PaletteItem {
            category: "Edit",
            title: "Undo Last File Operation".into(),
            shortcut: Some("Ctrl+Z"),
            icon: LucideIcon::Undo2,
            cmd: PaletteCommand::Undo,
        },
        PaletteItem {
            category: "Edit",
            title: "Redo Last File Operation".into(),
            shortcut: Some("Ctrl+Y"),
            icon: LucideIcon::Redo2,
            cmd: PaletteCommand::Redo,
        },
        PaletteItem {
            category: "Developer",
            title: "Open Terminal in Active Folder".into(),
            shortcut: None,
            icon: LucideIcon::Terminal,
            cmd: PaletteCommand::InFolder(FolderCommand::OpenTerminal),
        },
        PaletteItem {
            category: "Developer",
            title: "Open Active Folder in Code Editor".into(),
            shortcut: None,
            icon: LucideIcon::Code,
            cmd: PaletteCommand::InFolder(FolderCommand::OpenEditor),
        },
        PaletteItem {
            category: "App",
            title: "Open Settings".into(),
            shortcut: Some("Ctrl+,"),
            icon: LucideIcon::Settings,
            cmd: PaletteCommand::View(ViewCommand::OpenSettings),
        },
    ];

    for theme in ThemePreset::ALL {
        let title = match theme {
            ThemePreset::FilesSystem => "Theme: System (Files Auto)",
            ThemePreset::FilesDark => "Theme: Files Dark",
            ThemePreset::FilesLight => "Theme: Files Light",
            ThemePreset::ObsidianDark => "Theme: Obsidian Dark",
            ThemePreset::PiDark => "Theme: pi Dark",
        };
        items.push(PaletteItem {
            category: "Theme",
            title: title.into(),
            shortcut: None,
            icon: LucideIcon::Settings,
            cmd: PaletteCommand::View(ViewCommand::SetTheme(theme)),
        });
    }

    for accent in AccentPreset::ALL {
        let title = match accent {
            AccentPreset::FilesBlue => "Accent: Files Blue",
            AccentPreset::FilesCobalt => "Accent: Files Cobalt",
            AccentPreset::FilesTeal => "Accent: Files Mint",
            AccentPreset::Emerald => "Accent: Obsidian Emerald",
            AccentPreset::Violet => "Accent: Obsidian Violet",
            AccentPreset::Monochrome => "Accent: Obsidian Mono",
            AccentPreset::PiBlue => "Accent: pi Blue",
        };
        items.push(PaletteItem {
            category: "Accent",
            title: title.into(),
            shortcut: None,
            icon: LucideIcon::Settings,
            cmd: PaletteCommand::View(ViewCommand::SetAccent(accent)),
        });
    }

    items.extend(volumes.iter().map(|volume| PaletteItem {
        category: "Tools",
        title: format!("Analyze Space: {}", volume.display_name()).into(),
        shortcut: None,
        icon: LucideIcon::HardDrive,
        cmd: PaletteCommand::Disk(DiskCommand::AnalyzeTarget(DiskScanTarget::Volume(
            volume.clone(),
        ))),
    }));
    for volume in volumes.iter().filter(|v| v.root_path != Path::new("/")) {
        for (verb, icon, eject) in [
            ("Unmount", LucideIcon::Eject, false),
            ("Eject", LucideIcon::PowerOff, true),
        ] {
            items.push(PaletteItem {
                category: "Drives",
                title: format!("{verb} Drive: {}", volume.display_name()).into(),
                shortcut: None,
                icon,
                cmd: PaletteCommand::UnmountVolume {
                    mount_point: volume.root_path.clone(),
                    eject,
                },
            });
        }
    }
    items.extend(locked_drives.iter().map(|drive| PaletteItem {
        category: "Drives",
        title: format!("Unlock Encrypted Drive: {}", drive.display_title()).into(),
        shortcut: None,
        icon: LucideIcon::Lock,
        cmd: PaletteCommand::UnlockLuks(drive.clone()),
    }));

    items
}
