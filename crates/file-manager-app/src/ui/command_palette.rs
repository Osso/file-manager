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
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use gpui_kit::{Div, ScrollHandle, Stateful};
use std::path::PathBuf;

use crate::theme::{full_hit_input, soft_tint, solid};
use crate::ui::workspace::Workspace;
use gpui_kit::component::ActiveTheme as _;

mod items;

pub use items::all_palette_items;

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
    Selection(SelectionCommand),
    InFolder(FolderCommand),
    View(ViewCommand),
    NewTab,
    CloseTab,
    GoHome,
    /// A sidebar row (Trash, Quick Access, pinned folder, GTK bookmark, drive).
    GoTo(Location),
    RestoreAllTrash,
    EmptyTrash,
    Transfers(TransferCommand),
    Undo,
    Redo,
    UnlockLuks(LockedLuksVolume),
}

/// A command on the selected items of the active pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionCommand {
    BulkRename,
    QuickLook,
    CompressZip,
    ExtractArchive,
    CopySelectedPaths,
    OpenSelectedInNewTab,
    PinSelectedFolder,
}

/// A command that acts in the folder the active pane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderCommand {
    NewFolder,
    NewFile,
    OpenTerminal,
    OpenEditor,
}

/// A command that changes what the window shows or how it looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewCommand {
    ToggleSidebar,
    ToggleHidden,
    ToggleTabs,
    ToggleRestoreSession,
    ViewMode(ViewMode),
    GroupBy(GroupBy),
    Sort(SortColumn),
    OpenSettings,
    SetTheme(ThemePreset),
    SetAccent(AccentPreset),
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

impl PaletteCommand {
    /// Sorting, the treemap and the filters of the analyzer shown in the active pane.
    fn changes_analyzer_view(&self) -> bool {
        matches!(
            self,
            Self::Disk(
                DiskCommand::Sort(_)
                    | DiskCommand::ToggleTreemap
                    | DiskCommand::ToggleDeniedOnly
                    | DiskCommand::ClearFilters
            )
        )
    }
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

/// The row of `items` showing `command`, or the first row when none does. A drive's
/// "Analyze Space" row is found by its mount point: its free space changes after each copy.
pub fn palette_row_of(items: &[PaletteItem], command: Option<&PaletteCommand>) -> usize {
    let analyzed_drive = |cmd: &PaletteCommand| match cmd {
        PaletteCommand::Disk(DiskCommand::AnalyzeTarget(DiskScanTarget::Volume(volume))) => {
            Some(volume.root_path.clone())
        }
        _ => None,
    };
    let Some(command) = command else {
        return 0;
    };
    let drive = analyzed_drive(command);
    items
        .iter()
        .position(|item| match &drive {
            Some(root) => analyzed_drive(&item.cmd).as_ref() == Some(root),
            None => item.cmd == *command,
        })
        .unwrap_or(0)
}

/// The entries matching every word of `query`; `places` are the sidebar rows (name,
/// location), each listed as "Go to …". The commands that change the analyzer's view are
/// listed only when it is the active pane (`analyzer_active`): elsewhere they change nothing
/// visible.
pub fn filtered_palette_items(
    query: &str,
    volumes: &[VolumeInfo],
    locked_drives: &[LockedLuksVolume],
    places: &[(String, Location)],
    analyzer_active: bool,
) -> Vec<PaletteItem> {
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut all = all_palette_items(volumes, locked_drives);
    all.retain(|item| analyzer_active || !item.cmd.changes_analyzer_view());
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
            // Any letter, not only ASCII: "über" finds "Go to Über".
            let hay = format!("{} {}", item.category, item.title).to_lowercase();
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
        PaletteCommand::Disk(disk) => execute_disk_command(ws, disk, window, cx),
        PaletteCommand::UnmountVolume { mount_point, eject } => {
            ws.unmount_volume_at(mount_point, eject, window, cx);
        }
        PaletteCommand::Selection(selection) => {
            execute_selection_command(ws, selection, window, cx);
        }
        PaletteCommand::InFolder(folder) => execute_folder_command(ws, folder, window, cx),
        PaletteCommand::View(view) => execute_view_command(ws, view, window, cx),
        PaletteCommand::NewTab => ws.open_new_tab(Location::home(), window, cx),
        PaletteCommand::CloseTab => {
            let idx = ws.active_tab_index;
            ws.close_tab_at(idx, window, cx);
        }
        PaletteCommand::GoHome => ws.navigate_pane(Location::home(), window, cx),
        PaletteCommand::GoTo(target) => ws.navigate_pane(target, window, cx),
        PaletteCommand::RestoreAllTrash => ws.restore_all_trash_action(),
        PaletteCommand::EmptyTrash => ws.empty_trash_action(cx),
        PaletteCommand::Transfers(transfers) => execute_transfer_command(ws, transfers, cx),
        PaletteCommand::Undo => ws.undo_last_action(cx),
        PaletteCommand::Redo => ws.redo_last_action(cx),
        PaletteCommand::UnlockLuks(drive) => ws.open_luks_unlock_prompt(drive, window, cx),
    }
}

/// Runs a command on the active pane's selection from the palette.
fn execute_selection_command(
    ws: &mut Workspace,
    cmd: SelectionCommand,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match cmd {
        SelectionCommand::BulkRename => ws.open_bulk_rename_for_pane(window, cx),
        SelectionCommand::QuickLook => ws.toggle_quicklook(cx),
        SelectionCommand::CompressZip => ws.compress_selected_to_zip(cx),
        SelectionCommand::ExtractArchive => ws.extract_selected_archive_here(cx),
        SelectionCommand::CopySelectedPaths => ws.copy_selected_paths(cx),
        SelectionCommand::OpenSelectedInNewTab => ws.open_selected_in_new_tab(window, cx),
        SelectionCommand::PinSelectedFolder => ws.pin_selected_folder(cx),
    }
}

/// Runs a command in the active pane's folder from the palette; an error toast when the pane
/// does not show a folder on disk.
fn execute_folder_command(
    ws: &mut Workspace,
    cmd: FolderCommand,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let what = match cmd {
        FolderCommand::NewFolder => "create a folder",
        FolderCommand::NewFile => "create a file",
        FolderCommand::OpenTerminal => "open a terminal",
        FolderCommand::OpenEditor => "open the editor",
    };
    let Some(dir) = ws.active_local_folder(what, cx) else {
        return;
    };
    match cmd {
        FolderCommand::NewFolder => ws.open_new_folder_prompt(dir, window, cx),
        FolderCommand::NewFile => ws.open_new_file_prompt(dir, window, cx),
        FolderCommand::OpenTerminal => ws.open_terminal_at(&dir),
        FolderCommand::OpenEditor => ws.open_editor_at(&dir),
    }
}

/// Runs a view or appearance command from the palette.
fn execute_view_command(
    ws: &mut Workspace,
    cmd: ViewCommand,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match cmd {
        ViewCommand::ToggleSidebar => ws.toggle_sidebar(cx),
        ViewCommand::ToggleHidden => ws.toggle_hidden_for_pane(cx),
        ViewCommand::ToggleTabs => ws.toggle_show_tabs(cx),
        ViewCommand::ToggleRestoreSession => ws.toggle_restore_tabs_on_startup(window, cx),
        ViewCommand::ViewMode(m) => ws.set_pane_view_mode(m, cx),
        ViewCommand::GroupBy(g) => ws.set_pane_group_by(g, cx),
        ViewCommand::Sort(column) => ws.toggle_sort_column(column, cx),
        ViewCommand::OpenSettings => ws.open_settings_modal(cx),
        ViewCommand::SetTheme(theme) => ws.set_theme(theme, cx),
        ViewCommand::SetAccent(accent) => ws.set_accent(accent, cx),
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
        .on_key_down(cx.listener(handle_palette_key))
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
                .child(render_palette_input_bar(state, p, cx))
                .child(render_palette_list(items, selected_idx, state, p, cx)),
        )
}

/// Up / Down move the selection; Escape closes the palette.
fn handle_palette_key(
    ws: &mut Workspace,
    ev: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match ev.keystroke.key.as_str() {
        "up" => ws.move_command_palette_selection(-1, cx),
        "down" => ws.move_command_palette_selection(1, cx),
        "escape" => ws.close_command_palette(window, cx),
        _ => return,
    }
    cx.stop_propagation();
}

/// The query field between the palette icon and the close button.
fn render_palette_input_bar(
    state: &CommandPaletteState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let input = Input::new(&state.input)
        .with_size(Size::Small)
        .appearance(false);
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
            full_hit_input("cmd-palette-input-hit", &state.input, input)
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
        )
}

/// The matching commands, or "No matching commands".
fn render_palette_list(
    items: Vec<PaletteItem>,
    selected_idx: usize,
    state: &CommandPaletteState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    crate::ui::scroll_pane(
        v_flex()
            .id("cmd-palette-list")
            .track_scroll(&state.scroll)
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
            .children(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(idx, item)| render_palette_row(item, idx, idx == selected_idx, p, cx)),
            ),
        &state.scroll,
    )
    .flex_1()
    .min_h_0()
}

/// One command: icon, category chip, title and optional shortcut; a click runs it.
fn render_palette_row(
    item: PaletteItem,
    idx: usize,
    selected: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let cmd = item.cmd.clone();
    let shortcut = item.shortcut;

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
        .child(render_palette_row_label(item, selected, p))
        .when_some(shortcut, |el, sc| el.child(render_shortcut_chip(sc, p)))
}

/// Icon, category chip and title of a palette row.
fn render_palette_row_label(item: PaletteItem, selected: bool, p: Palette) -> impl IntoElement {
    let icon_color = if selected {
        p.accent_primary
    } else {
        p.text_secondary
    };
    let category: SharedString = item.category.into();
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(Icon::new(item.icon).xsmall().text_color(solid(icon_color)))
        .child(
            div()
                .px_1p5()
                .py_0p5()
                .rounded(px(3.))
                .bg(solid(p.bg_elevated))
                .text_size(px(12.))
                .text_color(solid(p.text_muted))
                .child(category),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_medium()
                .text_color(solid(p.text_primary))
                .child(item.title),
        )
}

/// The keyboard shortcut of a palette row, right-aligned.
fn render_shortcut_chip(shortcut: &'static str, p: Palette) -> impl IntoElement {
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
        .child(shortcut)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// User-approved 2026-12-11: the analyzer's view commands changed hidden state when
    /// another pane was active.
    #[test]
    fn analyzer_view_commands_are_listed_only_in_the_analyzer() {
        let titles = |active| -> Vec<String> {
            filtered_palette_items("disk analyzer:", &[], &[], &[], active)
                .into_iter()
                .map(|item| item.title.to_string())
                .collect()
        };
        assert!(titles(false).is_empty(), "{:?}", titles(false));
        assert!(titles(true).contains(&"Disk Analyzer: Show / Hide Treemap".to_string()));
        assert_eq!(titles(true).len(), 9);
        let open = filtered_palette_items("open disk space analyzer", &[], &[], &[], false);
        assert_eq!(open.len(), 1, "opening it stays listed everywhere");
    }

    /// Unmount and Eject are listed only for drives they can act on: not for a network
    /// mount such as sshfs, which udisksctl cannot unmount.
    #[test]
    fn unmount_is_listed_only_for_drives_it_can_unmount() {
        let drive = |root: &str, can_unmount| VolumeInfo {
            root_path: root.into(),
            short_name: root.into(),
            label: String::new(),
            file_system: "EXT4".into(),
            kind: file_manager_core::DriveKind::Fixed,
            total_bytes: 0,
            free_bytes: 0,
            can_unmount,
        };
        let volumes = [drive("/mnt/usb", true), drive("/mnt/remote", false)];
        let titles: Vec<String> = filtered_palette_items("drive:", &volumes, &[], &[], false)
            .into_iter()
            .map(|i| i.title.to_string())
            .collect();
        assert_eq!(
            titles,
            [
                "Unmount Drive: Local Disk (/mnt/usb)",
                "Eject Drive: Local Disk (/mnt/usb)"
            ]
        );
    }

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
            can_unmount: true,
        };
        let found: Vec<_> = filtered_palette_items(
            "analyze space:",
            std::slice::from_ref(&data),
            &[],
            &[],
            false,
        )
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
        let items = filtered_palette_items(
            "unlock vault",
            &[],
            std::slice::from_ref(&vault),
            &[],
            false,
        );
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
        assert!(filtered_palette_items("unlock", &[], &[], &[], false).is_empty());
    }

    /// A copy changes a drive's free space and relists the drives: the highlighted "Analyze
    /// Space" row of that drive stays highlighted instead of the first row.
    #[test]
    fn a_drive_row_stays_highlighted_when_its_free_space_changes() {
        let drive = |free_bytes| VolumeInfo {
            root_path: "/mnt/data".into(),
            short_name: "/mnt/data".into(),
            label: "Data".into(),
            file_system: "EXT4".into(),
            kind: file_manager_core::DriveKind::Fixed,
            total_bytes: 1000,
            free_bytes,
            can_unmount: true,
        };
        let highlighted = PaletteCommand::Disk(DiskCommand::AnalyzeTarget(DiskScanTarget::Volume(
            drive(500),
        )));
        let relisted = filtered_palette_items("analyze space:", &[drive(400)], &[], &[], false);
        assert_eq!(
            relisted[2].title.as_ref(),
            "Analyze Space: Data (/mnt/data)"
        );
        assert_eq!(palette_row_of(&relisted, Some(&highlighted)), 2);
        let all_drives = PaletteCommand::Disk(DiskCommand::AnalyzeChosenFolder);
        assert_eq!(palette_row_of(&relisted, Some(&all_drives)), 1);
        assert_eq!(
            palette_row_of(&[], Some(&highlighted)),
            0,
            "gone: the first row"
        );
    }

    /// Matching folds every letter's case, so a lowercase query finds an accented capital.
    #[test]
    fn a_query_matches_non_ascii_letters_in_any_case() {
        let places = [("Über".to_string(), Location::local("/data/Über"))];
        let titles: Vec<String> = filtered_palette_items("go to über", &[], &[], &places, false)
            .into_iter()
            .map(|i| i.title.to_string())
            .collect();
        assert_eq!(titles, ["Go to Über"]);
    }
}
