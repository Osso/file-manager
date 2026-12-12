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

/// What the commands that act on something have to act on, now.
#[derive(Clone, Copy, Default)]
pub struct PaletteContext {
    /// The disk analyzer is the active pane.
    pub analyzer_active: bool,
    /// The active pane has a selected item.
    pub has_selection: bool,
    /// A transfer that can be paused or resumed is running.
    pub pausable_jobs: bool,
    /// A transfer has not ended.
    pub running_jobs: bool,
    /// A transfer has ended and is still in the drawer.
    pub finished_jobs: bool,
}

impl PaletteCommand {
    /// Whether this command does something in `ctx`: one with nothing to act on is not listed
    /// (user decisions 2026-12-11).
    fn applies(&self, ctx: PaletteContext) -> bool {
        match self {
            Self::Disk(
                DiskCommand::Sort(_)
                | DiskCommand::ToggleTreemap
                | DiskCommand::ToggleDeniedOnly
                | DiskCommand::ClearFilters,
            ) => ctx.analyzer_active,
            Self::Selection(SelectionCommand::QuickLook) => ctx.has_selection,
            Self::Transfers(TransferCommand::PauseResume) => ctx.pausable_jobs,
            Self::Transfers(TransferCommand::CancelAll) => ctx.running_jobs,
            Self::Transfers(TransferCommand::ClearFinished) => ctx.finished_jobs,
            _ => true,
        }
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

/// Only add paths when the same sidebar label leads to different places.
fn sidebar_commands(places: &[(String, Location)]) -> impl Iterator<Item = PaletteItem> {
    let mut targets = std::collections::HashMap::new();
    for (name, target) in places {
        let first = targets.entry(name).or_insert(Some(target));
        if *first != Some(target) {
            *first = None;
        }
    }
    places.iter().map(move |(name, target)| {
        let title = match target.as_local_path() {
            Some(path) if targets[name].is_none() => format!("Go to {name} ({})", path.display()),
            _ => format!("Go to {name}"),
        };
        PaletteItem {
            category: "Sidebar",
            title: title.into(),
            shortcut: None,
            icon: LucideIcon::FolderOpen,
            cmd: PaletteCommand::GoTo(target.clone()),
        }
    })
}

/// The entries matching every word of `query`; `places` are the sidebar rows (name,
/// location), each listed as "Go to …". A command with nothing to act on in `ctx` is left out.
pub fn filtered_palette_items(
    query: &str,
    volumes: &[VolumeInfo],
    locked_drives: &[LockedLuksVolume],
    places: &[(String, Location)],
    ctx: PaletteContext,
) -> Vec<PaletteItem> {
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut all = all_palette_items(volumes, locked_drives);
    all.retain(|item| item.cmd.applies(ctx));
    all.extend(sidebar_commands(places));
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
            ws.open_disk_analyzer(None, window, cx);
            ws.pick_disk_analyzer_folder(cx);
        }
        DiskCommand::Open => {
            ws.open_disk_analyzer(None, window, cx);
        }
        DiskCommand::AnalyzeActiveFolder => ws.open_disk_analyzer_for_active_folder(window, cx),
        DiskCommand::AnalyzeTarget(target) => {
            ws.open_disk_analyzer(Some(target), window, cx);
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
mod tests;
