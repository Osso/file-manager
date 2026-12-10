use crate::theme::Palette;
use crate::ui::modals::{modal_backdrop, modal_card};
use file_manager_core::{
    AccentPreset, GroupBy, Location, SortColumn, ThemePreset, ViewMode, VolumeInfo,
};
use file_manager_disk::{DiskScanTarget, DiskSortColumn};
use file_manager_platform::LockedLuksVolume;
use gpui_kit::{
    Context, Entity, KeyDownEvent, MouseButton, MouseDownEvent, SharedString, Window,
    assets::IconName as LucideIcon,
    component::{
        Icon, Sizable as _, Size, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use gpui_kit::{Div, ScrollHandle, Stateful};
use std::path::{Path, PathBuf};

use crate::theme::{full_hit_input, soft_tint, solid};
use crate::ui::workspace::Workspace;
use gpui_kit::component::ActiveTheme as _;

/// Action dispatched when an entry is chosen from the `Ctrl+Shift+P` Command Palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteCommand {
    GlobalSearch,
    Disk(DiskCommand),
    /// Unmounts the drive at this mount point; with `eject`, also powers it off.
    UnmountVolume {
        mount_point: PathBuf,
        eject: bool,
    },
    BulkRename,
    QuickLook,
    CompressZip,
    ExtractArchive,
    NewTab,
    CloseTab,
    GoHome,
    /// A sidebar row (Trash, Quick Access, pinned folder, GTK bookmark, drive).
    GoTo(Location),
    ToggleSidebar,
    ToggleHidden,
    ToggleTabs,
    ToggleRestoreSession,
    ViewMode(ViewMode),
    GroupBy(GroupBy),
    Sort(SortColumn),
    CopySelectedPaths,
    OpenSelectedInNewTab,
    PinSelectedFolder,
    NewFolder,
    NewFile,
    RestoreAllTrash,
    EmptyTrash,
    Transfers(TransferCommand),
    Undo,
    Redo,
    OpenTerminal,
    OpenEditor,
    OpenSettings,
    SetTheme(ThemePreset),
    SetAccent(AccentPreset),
    UnlockLuks(LockedLuksVolume),
}

/// A disk analyzer command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskCommand {
    Open,
    AnalyzeActiveFolder,
    /// Opens the analyzer and scans this target, like its toolbar buttons.
    AnalyzeTarget(DiskScanTarget),
    /// Opens the analyzer and asks for a folder to scan, like its "Folder..." button.
    AnalyzeChosenFolder,
    Sort(DiskSortColumn),
    ToggleTreemap,
    ToggleDeniedOnly,
    ClearFilters,
}

/// A transfer drawer command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferCommand {
    PauseResume,
    CancelAll,
    ClearFinished,
}

#[derive(Clone)]
pub struct PaletteItem {
    pub category: &'static str,
    pub title: SharedString,
    pub shortcut: Option<&'static str>,
    pub icon: LucideIcon,
    pub cmd: PaletteCommand,
}

/// Interactive state for the `Ctrl+Shift+P` Command Palette overlay.
pub struct CommandPaletteState {
    pub input: Entity<InputState>,
    pub query: String,
    pub selected_idx: usize,
    /// Scroll of the result list, kept on the selected row as it moves.
    pub scroll: ScrollHandle,
}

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
            cmd: PaletteCommand::BulkRename,
        },
        PaletteItem {
            category: "Preview",
            title: "Toggle QuickLook Preview".into(),
            shortcut: Some("Space"),
            icon: LucideIcon::Eye,
            cmd: PaletteCommand::QuickLook,
        },
        PaletteItem {
            category: "Archive",
            title: "Compress Selected Items to ZIP".into(),
            shortcut: None,
            icon: LucideIcon::FileArchive,
            cmd: PaletteCommand::CompressZip,
        },
        PaletteItem {
            category: "Archive",
            title: "Extract Selected Archive Here".into(),
            shortcut: None,
            icon: LucideIcon::FolderOpen,
            cmd: PaletteCommand::ExtractArchive,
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
            cmd: PaletteCommand::Sort(SortColumn::Name),
        },
        PaletteItem {
            category: "View",
            title: "Sort by Date Modified".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Sort(SortColumn::Modified),
        },
        PaletteItem {
            category: "View",
            title: "Sort by Type".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Sort(SortColumn::Type),
        },
        PaletteItem {
            category: "View",
            title: "Sort by Size".into(),
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Sort(SortColumn::Size),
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
            cmd: PaletteCommand::ToggleSidebar,
        },
        PaletteItem {
            category: "View",
            title: "Toggle Hidden Files".into(),
            shortcut: Some("Ctrl+H"),
            icon: LucideIcon::EyeOff,
            cmd: PaletteCommand::ToggleHidden,
        },
        PaletteItem {
            category: "Layout",
            title: "Toggle Top Tab Bar".into(),
            shortcut: None,
            icon: LucideIcon::LayoutList,
            cmd: PaletteCommand::ToggleTabs,
        },
        PaletteItem {
            category: "App",
            title: "Toggle Restore Tabs & Window on Startup".into(),
            shortcut: None,
            icon: LucideIcon::RefreshCw,
            cmd: PaletteCommand::ToggleRestoreSession,
        },
        PaletteItem {
            category: "View",
            title: "Switch View: Miller Columns".into(),
            shortcut: None,
            icon: LucideIcon::Columns2,
            cmd: PaletteCommand::ViewMode(ViewMode::Columns),
        },
        PaletteItem {
            category: "View",
            title: "Switch View: Details Table".into(),
            shortcut: None,
            icon: LucideIcon::LayoutList,
            cmd: PaletteCommand::ViewMode(ViewMode::Details),
        },
        PaletteItem {
            category: "View",
            title: "Switch View: Thumbnail Grid".into(),
            shortcut: None,
            icon: LucideIcon::LayoutGrid,
            cmd: PaletteCommand::ViewMode(ViewMode::Grid),
        },
        PaletteItem {
            category: "View",
            title: "Switch View: Compact List".into(),
            shortcut: None,
            icon: LucideIcon::List,
            cmd: PaletteCommand::ViewMode(ViewMode::Compact),
        },
        PaletteItem {
            category: "View",
            title: "Group By: None".into(),
            shortcut: None,
            icon: LucideIcon::Ungroup,
            cmd: PaletteCommand::GroupBy(GroupBy::None),
        },
        PaletteItem {
            category: "View",
            title: "Group By: Type".into(),
            shortcut: None,
            icon: LucideIcon::Shapes,
            cmd: PaletteCommand::GroupBy(GroupBy::Type),
        },
        PaletteItem {
            category: "View",
            title: "Group By: Date Modified".into(),
            shortcut: None,
            icon: LucideIcon::CalendarDays,
            cmd: PaletteCommand::GroupBy(GroupBy::DateModified),
        },
        PaletteItem {
            category: "File",
            title: "Copy Path of Selection".into(),
            shortcut: None,
            icon: LucideIcon::Link,
            cmd: PaletteCommand::CopySelectedPaths,
        },
        PaletteItem {
            category: "File",
            title: "Open Selected Folder in New Tab".into(),
            shortcut: None,
            icon: LucideIcon::Plus,
            cmd: PaletteCommand::OpenSelectedInNewTab,
        },
        PaletteItem {
            category: "File",
            title: "Pin Selected Folder to Sidebar (Favorites)".into(),
            shortcut: None,
            icon: LucideIcon::Pin,
            cmd: PaletteCommand::PinSelectedFolder,
        },
        PaletteItem {
            category: "File",
            title: "Create New Folder".into(),
            shortcut: Some("Ctrl+Shift+N"),
            icon: LucideIcon::FolderPlus,
            cmd: PaletteCommand::NewFolder,
        },
        PaletteItem {
            category: "File",
            title: "Create New Empty File".into(),
            shortcut: None,
            icon: LucideIcon::FilePlus,
            cmd: PaletteCommand::NewFile,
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
            cmd: PaletteCommand::OpenTerminal,
        },
        PaletteItem {
            category: "Developer",
            title: "Open Active Folder in Code Editor".into(),
            shortcut: None,
            icon: LucideIcon::Code,
            cmd: PaletteCommand::OpenEditor,
        },
        PaletteItem {
            category: "App",
            title: "Open Settings".into(),
            shortcut: Some("Ctrl+,"),
            icon: LucideIcon::Settings,
            cmd: PaletteCommand::OpenSettings,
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
            cmd: PaletteCommand::SetTheme(theme),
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
            cmd: PaletteCommand::SetAccent(accent),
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

/// The entries matching every word of `query`; `places` are the sidebar rows (name,
/// location), each listed as "Go to …".
pub fn filtered_palette_items(
    query: &str,
    volumes: &[VolumeInfo],
    locked_drives: &[LockedLuksVolume],
    places: &[(String, Location)],
) -> Vec<PaletteItem> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let mut all = all_palette_items(volumes, locked_drives);
    all.extend(places.iter().map(|(name, target)| PaletteItem {
        category: "Sidebar",
        title: format!("Go to {name}").into(),
        shortcut: None,
        icon: LucideIcon::FolderOpen,
        cmd: PaletteCommand::GoTo(target.clone()),
    }));
    if terms.is_empty() {
        return all;
    }
    all.into_iter()
        .filter(|item| {
            let hay = format!("{} {}", item.category, item.title).to_ascii_lowercase();
            terms.iter().all(|t| hay.contains(t.as_str()))
        })
        .collect()
}

/// The folder the active pane shows, or `None` with an error toast when it is not a folder on
/// disk (an archive, search results, the Trash) that `what` could open in.
fn active_local_folder(
    ws: &mut Workspace,
    what: &str,
    cx: &mut Context<Workspace>,
) -> Option<PathBuf> {
    let dir = ws
        .active_tab()
        .and_then(|t| t.model.pane.location.as_local_path())
        .map(Path::to_path_buf);
    if dir.is_none() {
        ws.show_error_toast(
            format!("The active pane is not a folder on disk, so it cannot {what} there"),
            cx,
        );
    }
    dir
}

/// Executes a chosen Command Palette action on `Workspace`.
pub fn execute_palette_command(
    ws: &mut Workspace,
    cmd: PaletteCommand,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match cmd {
        PaletteCommand::GlobalSearch => ws.open_global_search(window, cx),
        PaletteCommand::Disk(disk) => execute_disk_command(ws, disk, window, cx),
        PaletteCommand::UnmountVolume { mount_point, eject } => {
            ws.unmount_volume_at(mount_point, eject, window, cx);
        }
        PaletteCommand::BulkRename => ws.open_bulk_rename_for_pane(window, cx),
        PaletteCommand::QuickLook => ws.toggle_quicklook(cx),
        PaletteCommand::CompressZip => ws.compress_selected_to_zip(cx),
        PaletteCommand::ExtractArchive => ws.extract_selected_archive_here(cx),
        PaletteCommand::NewTab => ws.open_new_tab(Location::home(), window, cx),
        PaletteCommand::CloseTab => {
            let idx = ws.active_tab_index;
            ws.close_tab_at(idx, window, cx);
        }
        PaletteCommand::GoHome => ws.navigate_pane(Location::home(), window, cx),
        PaletteCommand::GoTo(target) => ws.navigate_pane(target, window, cx),
        PaletteCommand::ToggleSidebar => ws.toggle_sidebar(cx),
        PaletteCommand::ToggleHidden => ws.toggle_hidden_for_pane(cx),
        PaletteCommand::ToggleTabs => ws.toggle_show_tabs(cx),
        PaletteCommand::ToggleRestoreSession => ws.toggle_restore_tabs_on_startup(window, cx),
        PaletteCommand::ViewMode(m) => ws.set_pane_view_mode(m, cx),
        PaletteCommand::GroupBy(g) => ws.set_pane_group_by(g, cx),
        PaletteCommand::Sort(column) => ws.toggle_sort_column(column, cx),
        PaletteCommand::CopySelectedPaths => ws.copy_selected_paths(cx),
        PaletteCommand::OpenSelectedInNewTab => ws.open_selected_in_new_tab(window, cx),
        PaletteCommand::PinSelectedFolder => ws.pin_selected_folder(cx),
        PaletteCommand::NewFolder => {
            if let Some(dir) = active_local_folder(ws, "create a folder", cx) {
                ws.open_new_folder_prompt(dir, window, cx);
            }
        }
        PaletteCommand::NewFile => {
            if let Some(dir) = active_local_folder(ws, "create a file", cx) {
                ws.open_new_file_prompt(dir, window, cx);
            }
        }
        PaletteCommand::RestoreAllTrash => ws.restore_all_trash_action(),
        PaletteCommand::EmptyTrash => ws.empty_trash_action(cx),
        PaletteCommand::Transfers(transfers) => execute_transfer_command(ws, transfers, cx),
        PaletteCommand::Undo => ws.undo_last_action(cx),
        PaletteCommand::Redo => ws.redo_last_action(cx),
        PaletteCommand::OpenTerminal => {
            if let Some(dir) = active_local_folder(ws, "open a terminal", cx) {
                ws.open_terminal_at(&dir);
            }
        }
        PaletteCommand::OpenEditor => {
            if let Some(dir) = active_local_folder(ws, "open the editor", cx) {
                ws.open_editor_at(&dir);
            }
        }
        PaletteCommand::OpenSettings => ws.open_settings_modal(cx),
        PaletteCommand::SetTheme(theme) => ws.set_theme(theme, cx),
        PaletteCommand::SetAccent(accent) => ws.set_accent(accent, cx),
        PaletteCommand::UnlockLuks(drive) => ws.open_luks_unlock_prompt(drive, window, cx),
    }
}

/// Runs a disk analyzer command from the palette.
fn execute_disk_command(
    ws: &mut Workspace,
    cmd: DiskCommand,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match cmd {
        DiskCommand::AnalyzeChosenFolder => {
            ws.open_disk_analyzer(None, ws.settings.show_tabs, window, cx);
            ws.pick_disk_analyzer_folder(cx);
        }
        DiskCommand::Open => {
            ws.open_disk_analyzer(None, ws.settings.show_tabs, window, cx);
        }
        DiskCommand::AnalyzeActiveFolder => ws.open_disk_analyzer_for_active_folder(window, cx),
        DiskCommand::AnalyzeTarget(target) => {
            ws.open_disk_analyzer(Some(target), ws.settings.show_tabs, window, cx);
        }
        DiskCommand::Sort(column) => ws.set_disk_sort_column(column, cx),
        DiskCommand::ToggleTreemap => ws.toggle_disk_treemap(cx),
        DiskCommand::ToggleDeniedOnly => ws.toggle_disk_denied_only(cx),
        DiskCommand::ClearFilters => {
            ws.disk_analyzer.denied_only = false;
            ws.clear_disk_filter(window, cx);
            ws.set_disk_ext_filter(None, false, cx);
        }
    }
}

/// Runs a transfer drawer command from the palette.
fn execute_transfer_command(ws: &mut Workspace, cmd: TransferCommand, cx: &mut Context<Workspace>) {
    match cmd {
        TransferCommand::PauseResume => ws.toggle_pause_all_transfers(cx),
        TransferCommand::CancelAll => ws.cancel_all_transfers(cx),
        TransferCommand::ClearFinished => ws.clear_finished_transfers(cx),
    }
}

/// Renders the `Ctrl+Shift+P` Command Palette floating modal.
pub fn render_command_palette_modal(
    ws: &Workspace,
    state: &CommandPaletteState,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let items = ws.palette_items(&state.query);
    let selected_idx = state.selected_idx.min(items.len().saturating_sub(1));

    div()
        .id("cmd-palette-overlay")
        .absolute()
        .inset_0()
        .flex()
        .items_start()
        .justify_center()
        .pt(px(86.))
        .occlude()
        .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
            match ev.keystroke.key.as_str() {
                "up" => {
                    this.move_command_palette_selection(-1, cx);
                    cx.stop_propagation();
                }
                "down" => {
                    this.move_command_palette_selection(1, cx);
                    cx.stop_propagation();
                }
                "escape" => {
                    this.close_command_palette(window, cx);
                    cx.stop_propagation();
                }
                _ => {}
            }
        }))
        .child(modal_backdrop(
            "cmd-palette-backdrop",
            p,
            cx,
            |this, window, cx| this.close_command_palette(window, cx),
        ))
        .child(
            modal_card("cmd-palette-card", 620., p, cx)
                .relative()
                .max_h(px(480.))
                .child(
                    h_flex()
                        .w_full()
                        .h(px(44.))
                        .px_3p5()
                        .gap_2()
                        .flex_shrink_0()
                        .items_center()
                        .bg(solid(p.bg_elevated))
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(
                            Icon::new(LucideIcon::Terminal)
                                .small()
                                .text_color(solid(p.accent_primary)),
                        )
                        .child(
                            full_hit_input(
                                "cmd-palette-input-hit",
                                &state.input,
                                Input::new(&state.input)
                                    .with_size(Size::Small)
                                    .appearance(false),
                            )
                            .flex_1()
                            .min_w_0(),
                        )
                        .child(
                            Button::new("cp-close")
                                .with_size(Size::XSmall)
                                .ghost()
                                .icon(LucideIcon::X)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_command_palette(window, cx);
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .id("cmd-palette-list")
                        .track_scroll(&state.scroll)
                        .flex_1()
                        .min_h_0()
                        // Not overflow_y_scrollbar(): its wrapper tracks its own handle, which
                        // would ignore `state.scroll` and its scroll_to_item.
                        .overflow_y_scroll()
                        .p_1p5()
                        .gap_0p5()
                        .bg(solid(p.bg_base))
                        .when(items.is_empty(), |el| {
                            el.child(
                                div()
                                    .py_6()
                                    .text_center()
                                    .text_xs()
                                    .text_color(solid(p.text_muted))
                                    .child("No matching commands"),
                            )
                        })
                        .children(items.into_iter().enumerate().map(|(idx, item)| {
                            render_palette_row(item, idx, idx == selected_idx, p, cx)
                        }))
                        .vertical_scrollbar(&state.scroll),
                ),
        )
}

/// One command: icon, category chip, title and optional shortcut; a click runs it.
fn render_palette_row(
    item: PaletteItem,
    idx: usize,
    selected: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let cmd = item.cmd;
    let cat: SharedString = item.category.into();
    let title = item.title;

    h_flex()
        .id(("cp-row", idx))
        .w_full()
        .h(px(36.))
        .flex_shrink_0()
        .px_2p5()
        .gap_2()
        .items_center()
        .justify_between()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(if selected {
            soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 })
        } else {
            gpui_kit::transparent_black()
        })
        .hover(move |s| if selected { s } else { s.bg(solid(p.bg_hover)) })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                this.close_command_palette(window, cx);
                execute_palette_command(this, cmd.clone(), window, cx);
            }),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(Icon::new(item.icon).xsmall().text_color(solid(if selected {
                    p.accent_primary
                } else {
                    p.text_secondary
                })))
                .child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(3.))
                        .bg(solid(p.bg_elevated))
                        .text_size(px(12.))
                        .text_color(solid(p.text_muted))
                        .child(cat),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_medium()
                        .text_color(solid(p.text_primary))
                        .child(title),
                ),
        )
        .when_some(item.shortcut, |el, sc| {
            el.child(
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .py_0p5()
                    .rounded(px(3.))
                    .bg(solid(p.bg_surface))
                    .border_1()
                    .border_color(solid(p.border_subtle))
                    .text_size(px(12.))
                    .text_color(solid(p.text_muted))
                    .child(sc),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_disk_analyzer_target_has_an_entry() {
        let data = VolumeInfo {
            root_path: "/mnt/data".into(),
            short_name: "/mnt/data".into(),
            label: "Data".into(),
            file_system: "EXT4".into(),
            kind: file_manager_core::DriveKind::Fixed,
            total_bytes: 0,
            free_bytes: 0,
        };
        let found: Vec<_> =
            filtered_palette_items("analyze space:", std::slice::from_ref(&data), &[], &[])
                .into_iter()
                .map(|i| (i.title.to_string(), i.cmd))
                .collect();
        assert_eq!(
            found,
            vec![
                (
                    "Analyze Space: All Drives".to_string(),
                    PaletteCommand::Disk(DiskCommand::AnalyzeTarget(
                        DiskScanTarget::AllFixedDrives
                    ))
                ),
                (
                    "Analyze Space: Choose Folder...".to_string(),
                    PaletteCommand::Disk(DiskCommand::AnalyzeChosenFolder)
                ),
                (
                    "Analyze Space: Data (/mnt/data)".to_string(),
                    PaletteCommand::Disk(DiskCommand::AnalyzeTarget(DiskScanTarget::Volume(data)))
                ),
            ]
        );
    }

    #[test]
    fn each_locked_drive_gets_an_unlock_entry_found_by_its_label() {
        let vault = LockedLuksVolume {
            device: "/dev/sdb1".into(),
            name: "sdb1".into(),
            label: "Vault".into(),
            size_bytes: 500_000_000,
        };
        let items = filtered_palette_items("unlock vault", &[], std::slice::from_ref(&vault), &[]);
        let found: Vec<_> = items
            .iter()
            .map(|i| (i.title.to_string(), i.cmd.clone()))
            .collect();
        assert_eq!(
            found,
            vec![(
                "Unlock Encrypted Drive: Vault (sdb1)".to_string(),
                PaletteCommand::UnlockLuks(vault)
            )]
        );
        assert!(filtered_palette_items("unlock", &[], &[], &[]).is_empty());
    }
}
