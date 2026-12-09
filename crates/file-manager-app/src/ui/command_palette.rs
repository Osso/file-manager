use crate::theme::Palette;
use crate::ui::modals::{modal_backdrop, modal_card};
use file_manager_core::{AccentPreset, GroupBy, Location, SortColumn, ThemePreset, ViewMode};
use file_manager_disk::DiskSortColumn;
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

use crate::theme::{full_hit_input, soft_tint, solid};
use crate::ui::workspace::Workspace;
use gpui_kit::component::ActiveTheme as _;

/// Action dispatched when an entry is chosen from the `Ctrl+Shift+P` Command Palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteCommand {
    GlobalSearch,
    OpenDiskAnalyzer,
    AnalyzeActiveFolder,
    BulkRename,
    QuickLook,
    CompressZip,
    ExtractArchive,
    NewTab,
    CloseTab,
    GoHome,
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
    DiskSort(DiskSortColumn),
    DiskToggleTreemap,
    DiskToggleDeniedOnly,
    DiskClearFilters,
    PauseResumeTransfers,
    CancelTransfers,
    ClearFinishedTransfers,
    Undo,
    Redo,
    OpenTerminal,
    OpenEditor,
    OpenSettings,
    SetTheme(ThemePreset),
    SetAccent(AccentPreset),
}

#[derive(Clone, Copy)]
pub struct PaletteItem {
    pub id: &'static str,
    pub category: &'static str,
    pub title: &'static str,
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

pub fn all_palette_items() -> Vec<PaletteItem> {
    let mut items = vec![
        PaletteItem {
            id: "cp-global-search",
            category: "Search",
            title: "Global File Search",
            shortcut: Some("Ctrl+K"),
            icon: LucideIcon::Search,
            cmd: PaletteCommand::GlobalSearch,
        },
        PaletteItem {
            id: "cp-disk-analyzer",
            category: "Tools",
            title: "Open Disk Space Analyzer",
            shortcut: None,
            icon: LucideIcon::HardDrive,
            cmd: PaletteCommand::OpenDiskAnalyzer,
        },
        PaletteItem {
            id: "cp-analyze-active-folder",
            category: "Tools",
            title: "Analyze Active Folder Space",
            shortcut: None,
            icon: LucideIcon::HardDrive,
            cmd: PaletteCommand::AnalyzeActiveFolder,
        },
        PaletteItem {
            id: "cp-bulk-rename",
            category: "Tools",
            title: "Bulk Rename Selected Items",
            shortcut: Some("Ctrl+Shift+R"),
            icon: LucideIcon::Pencil,
            cmd: PaletteCommand::BulkRename,
        },
        PaletteItem {
            id: "cp-quicklook",
            category: "Preview",
            title: "Toggle QuickLook Preview",
            shortcut: Some("Space"),
            icon: LucideIcon::Eye,
            cmd: PaletteCommand::QuickLook,
        },
        PaletteItem {
            id: "cp-zip",
            category: "Archive",
            title: "Compress Selected Items to ZIP",
            shortcut: None,
            icon: LucideIcon::FileArchive,
            cmd: PaletteCommand::CompressZip,
        },
        PaletteItem {
            id: "cp-extract",
            category: "Archive",
            title: "Extract Selected Archive Here",
            shortcut: None,
            icon: LucideIcon::FolderOpen,
            cmd: PaletteCommand::ExtractArchive,
        },
        PaletteItem {
            id: "cp-trash-restore-all",
            category: "Trash",
            title: "Trash: Restore All",
            shortcut: None,
            icon: LucideIcon::ArchiveRestore,
            cmd: PaletteCommand::RestoreAllTrash,
        },
        PaletteItem {
            id: "cp-trash-empty",
            category: "Trash",
            title: "Trash: Empty Trash",
            shortcut: None,
            icon: LucideIcon::Trash,
            cmd: PaletteCommand::EmptyTrash,
        },
        PaletteItem {
            id: "cp-sort-name",
            category: "View",
            title: "Sort by Name",
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Sort(SortColumn::Name),
        },
        PaletteItem {
            id: "cp-sort-modified",
            category: "View",
            title: "Sort by Date Modified",
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Sort(SortColumn::Modified),
        },
        PaletteItem {
            id: "cp-sort-type",
            category: "View",
            title: "Sort by Type",
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Sort(SortColumn::Type),
        },
        PaletteItem {
            id: "cp-sort-size",
            category: "View",
            title: "Sort by Size",
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::Sort(SortColumn::Size),
        },
        PaletteItem {
            id: "cp-disk-sort-name",
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by Name",
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::DiskSort(DiskSortColumn::Name),
        },
        PaletteItem {
            id: "cp-disk-sort-size",
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by Total Size",
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::DiskSort(DiskSortColumn::LogicalSize),
        },
        PaletteItem {
            id: "cp-disk-sort-alloc",
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by Allocated",
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::DiskSort(DiskSortColumn::AllocatedSize),
        },
        PaletteItem {
            id: "cp-disk-sort-pct",
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by % of Parent",
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::DiskSort(DiskSortColumn::PercentOfParent),
        },
        PaletteItem {
            id: "cp-disk-sort-items",
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by Items",
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::DiskSort(DiskSortColumn::ItemCount),
        },
        PaletteItem {
            id: "cp-disk-sort-modified",
            category: "Disk Analyzer",
            title: "Disk Analyzer: Sort by Modified",
            shortcut: None,
            icon: LucideIcon::ArrowDownUp,
            cmd: PaletteCommand::DiskSort(DiskSortColumn::Modified),
        },
        PaletteItem {
            id: "cp-disk-treemap",
            category: "Disk Analyzer",
            title: "Disk Analyzer: Show / Hide Treemap",
            shortcut: None,
            icon: LucideIcon::LayoutDashboard,
            cmd: PaletteCommand::DiskToggleTreemap,
        },
        PaletteItem {
            id: "cp-disk-denied",
            category: "Disk Analyzer",
            title: "Disk Analyzer: Only Access-Denied Folders On / Off",
            shortcut: None,
            icon: LucideIcon::ShieldAlert,
            cmd: PaletteCommand::DiskToggleDeniedOnly,
        },
        PaletteItem {
            id: "cp-disk-clear-filters",
            category: "Disk Analyzer",
            title: "Disk Analyzer: Clear Filters",
            shortcut: None,
            icon: LucideIcon::FunnelX,
            cmd: PaletteCommand::DiskClearFilters,
        },
        PaletteItem {
            id: "cp-xfer-pause",
            category: "Transfers",
            title: "Transfers: Pause / Resume All",
            shortcut: None,
            icon: LucideIcon::Pause,
            cmd: PaletteCommand::PauseResumeTransfers,
        },
        PaletteItem {
            id: "cp-xfer-cancel",
            category: "Transfers",
            title: "Transfers: Cancel All",
            shortcut: None,
            icon: LucideIcon::CircleX,
            cmd: PaletteCommand::CancelTransfers,
        },
        PaletteItem {
            id: "cp-xfer-clear",
            category: "Transfers",
            title: "Transfers: Clear Finished",
            shortcut: None,
            icon: LucideIcon::ListX,
            cmd: PaletteCommand::ClearFinishedTransfers,
        },
        PaletteItem {
            id: "cp-new-tab",
            category: "Navigation",
            title: "Open New Tab",
            shortcut: Some("Ctrl+T"),
            icon: LucideIcon::Plus,
            cmd: PaletteCommand::NewTab,
        },
        PaletteItem {
            id: "cp-close-tab",
            category: "Navigation",
            title: "Close Current Tab",
            shortcut: Some("Ctrl+W"),
            icon: LucideIcon::X,
            cmd: PaletteCommand::CloseTab,
        },
        PaletteItem {
            id: "cp-home",
            category: "Navigation",
            title: "Go to Home Folder",
            shortcut: None,
            icon: LucideIcon::House,
            cmd: PaletteCommand::GoHome,
        },
        PaletteItem {
            id: "cp-sidebar",
            category: "Layout",
            title: "Toggle Left Sidebar",
            shortcut: Some("Ctrl+B"),
            icon: LucideIcon::List,
            cmd: PaletteCommand::ToggleSidebar,
        },
        PaletteItem {
            id: "cp-hidden",
            category: "View",
            title: "Toggle Hidden Files",
            shortcut: Some("Ctrl+H"),
            icon: LucideIcon::EyeOff,
            cmd: PaletteCommand::ToggleHidden,
        },
        PaletteItem {
            id: "cp-tabs",
            category: "Layout",
            title: "Toggle Top Tab Bar",
            shortcut: None,
            icon: LucideIcon::LayoutList,
            cmd: PaletteCommand::ToggleTabs,
        },
        PaletteItem {
            id: "cp-restore-session",
            category: "App",
            title: "Toggle Restore Tabs & Window on Startup",
            shortcut: None,
            icon: LucideIcon::RefreshCw,
            cmd: PaletteCommand::ToggleRestoreSession,
        },
        PaletteItem {
            id: "cp-vm-columns",
            category: "View",
            title: "Switch View: Miller Columns",
            shortcut: None,
            icon: LucideIcon::Columns2,
            cmd: PaletteCommand::ViewMode(ViewMode::Columns),
        },
        PaletteItem {
            id: "cp-vm-details",
            category: "View",
            title: "Switch View: Details Table",
            shortcut: None,
            icon: LucideIcon::LayoutList,
            cmd: PaletteCommand::ViewMode(ViewMode::Details),
        },
        PaletteItem {
            id: "cp-vm-grid",
            category: "View",
            title: "Switch View: Thumbnail Grid",
            shortcut: None,
            icon: LucideIcon::LayoutGrid,
            cmd: PaletteCommand::ViewMode(ViewMode::Grid),
        },
        PaletteItem {
            id: "cp-vm-compact",
            category: "View",
            title: "Switch View: Compact List",
            shortcut: None,
            icon: LucideIcon::List,
            cmd: PaletteCommand::ViewMode(ViewMode::Compact),
        },
        PaletteItem {
            id: "cp-group-none",
            category: "View",
            title: "Group By: None",
            shortcut: None,
            icon: LucideIcon::Ungroup,
            cmd: PaletteCommand::GroupBy(GroupBy::None),
        },
        PaletteItem {
            id: "cp-group-type",
            category: "View",
            title: "Group By: Type",
            shortcut: None,
            icon: LucideIcon::Shapes,
            cmd: PaletteCommand::GroupBy(GroupBy::Type),
        },
        PaletteItem {
            id: "cp-group-date",
            category: "View",
            title: "Group By: Date Modified",
            shortcut: None,
            icon: LucideIcon::CalendarDays,
            cmd: PaletteCommand::GroupBy(GroupBy::DateModified),
        },
        PaletteItem {
            id: "cp-copy-path",
            category: "File",
            title: "Copy Path of Selection",
            shortcut: None,
            icon: LucideIcon::Link,
            cmd: PaletteCommand::CopySelectedPaths,
        },
        PaletteItem {
            id: "cp-open-new-tab",
            category: "File",
            title: "Open Selected Folder in New Tab",
            shortcut: None,
            icon: LucideIcon::Plus,
            cmd: PaletteCommand::OpenSelectedInNewTab,
        },
        PaletteItem {
            id: "cp-pin-folder",
            category: "File",
            title: "Pin Selected Folder to Sidebar (Favorites)",
            shortcut: None,
            icon: LucideIcon::Pin,
            cmd: PaletteCommand::PinSelectedFolder,
        },
        PaletteItem {
            id: "cp-new-folder",
            category: "File",
            title: "Create New Folder",
            shortcut: Some("Ctrl+Shift+N"),
            icon: LucideIcon::FolderPlus,
            cmd: PaletteCommand::NewFolder,
        },
        PaletteItem {
            id: "cp-new-file",
            category: "File",
            title: "Create New Empty File",
            shortcut: None,
            icon: LucideIcon::FilePlus,
            cmd: PaletteCommand::NewFile,
        },
        PaletteItem {
            id: "cp-undo",
            category: "Edit",
            title: "Undo Last File Operation",
            shortcut: Some("Ctrl+Z"),
            icon: LucideIcon::Undo2,
            cmd: PaletteCommand::Undo,
        },
        PaletteItem {
            id: "cp-redo",
            category: "Edit",
            title: "Redo Last File Operation",
            shortcut: Some("Ctrl+Y"),
            icon: LucideIcon::Redo2,
            cmd: PaletteCommand::Redo,
        },
        PaletteItem {
            id: "cp-terminal",
            category: "Developer",
            title: "Open Terminal in Active Folder",
            shortcut: None,
            icon: LucideIcon::Terminal,
            cmd: PaletteCommand::OpenTerminal,
        },
        PaletteItem {
            id: "cp-editor",
            category: "Developer",
            title: "Open Active Folder in Code Editor",
            shortcut: None,
            icon: LucideIcon::Code,
            cmd: PaletteCommand::OpenEditor,
        },
        PaletteItem {
            id: "cp-settings",
            category: "App",
            title: "Open Settings",
            shortcut: Some("Ctrl+,"),
            icon: LucideIcon::Settings,
            cmd: PaletteCommand::OpenSettings,
        },
    ];

    for theme in ThemePreset::ALL {
        let (id, title) = match theme {
            ThemePreset::FilesSystem => ("cp-th-sys", "Theme: System (Files Auto)"),
            ThemePreset::FilesDark => ("cp-th-fdark", "Theme: Files Dark"),
            ThemePreset::FilesLight => ("cp-th-flight", "Theme: Files Light"),
            ThemePreset::ObsidianDark => ("cp-th-obs", "Theme: Obsidian Dark"),
            ThemePreset::PiDark => ("cp-th-pi", "Theme: pi Dark"),
        };
        items.push(PaletteItem {
            id,
            category: "Theme",
            title,
            shortcut: None,
            icon: LucideIcon::Settings,
            cmd: PaletteCommand::SetTheme(theme),
        });
    }

    for accent in AccentPreset::ALL {
        let (id, title) = match accent {
            AccentPreset::FilesBlue => ("cp-ac-fblue", "Accent: Files Blue"),
            AccentPreset::FilesCobalt => ("cp-ac-fcob", "Accent: Files Cobalt"),
            AccentPreset::FilesTeal => ("cp-ac-fmint", "Accent: Files Mint"),
            AccentPreset::Emerald => ("cp-ac-emer", "Accent: Obsidian Emerald"),
            AccentPreset::Violet => ("cp-ac-viol", "Accent: Obsidian Violet"),
            AccentPreset::Monochrome => ("cp-ac-mono", "Accent: Obsidian Mono"),
            AccentPreset::PiBlue => ("cp-ac-pi", "Accent: pi Blue"),
        };
        items.push(PaletteItem {
            id,
            category: "Accent",
            title,
            shortcut: None,
            icon: LucideIcon::Settings,
            cmd: PaletteCommand::SetAccent(accent),
        });
    }

    items
}

pub fn filtered_palette_items(query: &str) -> Vec<PaletteItem> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let all = all_palette_items();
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

/// Executes a chosen Command Palette action on `Workspace`.
pub fn execute_palette_command(
    ws: &mut Workspace,
    cmd: PaletteCommand,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match cmd {
        PaletteCommand::GlobalSearch => ws.open_global_search(window, cx),
        PaletteCommand::OpenDiskAnalyzer => {
            ws.open_disk_analyzer(None, ws.settings.show_tabs, window, cx);
        }
        PaletteCommand::AnalyzeActiveFolder => ws.open_disk_analyzer_for_active_folder(window, cx),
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
            if let Some(dir) = ws
                .active_tab()
                .and_then(|t| t.model.pane.location.as_local_path())
                .map(|p| p.to_path_buf())
            {
                ws.open_new_folder_prompt(dir, window, cx);
            }
        }
        PaletteCommand::NewFile => {
            if let Some(dir) = ws
                .active_tab()
                .and_then(|t| t.model.pane.location.as_local_path())
                .map(|p| p.to_path_buf())
            {
                ws.open_new_file_prompt(dir, window, cx);
            }
        }
        PaletteCommand::RestoreAllTrash => ws.restore_all_trash_action(),
        PaletteCommand::EmptyTrash => ws.empty_trash_action(cx),
        PaletteCommand::DiskSort(column) => ws.set_disk_sort_column(column, cx),
        PaletteCommand::DiskToggleTreemap => ws.toggle_disk_treemap(cx),
        PaletteCommand::DiskToggleDeniedOnly => ws.toggle_disk_denied_only(cx),
        PaletteCommand::DiskClearFilters => {
            ws.disk_analyzer.denied_only = false;
            ws.clear_disk_filter(window, cx);
            ws.set_disk_ext_filter(None, false, cx);
        }
        PaletteCommand::PauseResumeTransfers => ws.toggle_pause_all_transfers(cx),
        PaletteCommand::CancelTransfers => ws.cancel_all_transfers(cx),
        PaletteCommand::ClearFinishedTransfers => ws.clear_finished_transfers(cx),
        PaletteCommand::Undo => ws.undo_last_action(cx),
        PaletteCommand::Redo => ws.redo_last_action(cx),
        PaletteCommand::OpenTerminal => {
            if let Some(dir) = ws
                .active_tab()
                .and_then(|t| t.model.pane.location.as_local_path())
                .map(|p| p.to_path_buf())
            {
                ws.open_terminal_at(&dir);
            }
        }
        PaletteCommand::OpenEditor => {
            if let Some(dir) = ws
                .active_tab()
                .and_then(|t| t.model.pane.location.as_local_path())
                .map(|p| p.to_path_buf())
            {
                ws.open_editor_at(&dir);
            }
        }
        PaletteCommand::OpenSettings => ws.open_settings_modal(cx),
        PaletteCommand::SetTheme(theme) => ws.set_theme(theme, cx),
        PaletteCommand::SetAccent(accent) => ws.set_accent(accent, cx),
    }
}

/// Renders the `Ctrl+Shift+P` Command Palette floating modal.
pub fn render_command_palette_modal(
    ws: &Workspace,
    state: &CommandPaletteState,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let items = filtered_palette_items(&state.query);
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
                            render_palette_row(item, idx == selected_idx, p, cx)
                        }))
                        .vertical_scrollbar(&state.scroll),
                ),
        )
}

/// One command: icon, category chip, title and optional shortcut; a click runs it.
fn render_palette_row(
    item: PaletteItem,
    selected: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let cmd = item.cmd;
    let cat: SharedString = item.category.into();
    let title: SharedString = item.title.into();

    h_flex()
        .id(item.id)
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
                execute_palette_command(this, cmd, window, cx);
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
