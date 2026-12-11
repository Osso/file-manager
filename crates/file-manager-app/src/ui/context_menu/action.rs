//! Dispatch selected context menu actions to the workspace.

use super::*;

pub(super) fn execute_action(
    ws: &mut Workspace,
    action: MenuAction,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match action {
        MenuAction::OpenEntry(loc, is_dir) => ws.open_location_or_file(loc, is_dir, window, cx),
        MenuAction::OpenInNewWindow(path) => ws.open_in_new_window(path, cx),
        MenuAction::ShowProperties(path) => ws.open_properties(&path, cx),
        MenuAction::OpenWith(path) => ws.open_with_for(&path),
        MenuAction::QuickLook => ws.toggle_quicklook(cx),
        MenuAction::OpenNewTab(loc) => ws.open_new_tab(loc, window, cx),
        MenuAction::SetGroupBy(group_by) => ws.set_pane_group_by(group_by, cx),
        MenuAction::OpenTerminal(path) => ws.open_terminal_at(&path),
        MenuAction::OpenEditor(path) => ws.open_editor_at(&path),
        MenuAction::TrashSelected => ws.trash_selected(cx),
        MenuAction::PermanentDeleteSelected => ws.prompt_permanent_delete(cx),
        MenuAction::RefreshPane => ws.refresh_pane(cx),
        MenuAction::AnalyzeDiskTarget(target) => {
            ws.open_disk_analyzer(Some(target), ws.settings.show_tabs, window, cx);
        }
        MenuAction::Clipboard(action) => execute_clipboard_action(ws, action, cx),
        MenuAction::Item(action) => execute_item_action(ws, action, window, cx),
        MenuAction::Sidebar(action) => execute_sidebar_action(ws, action, window, cx),
        MenuAction::Disk(action) => execute_disk_action(ws, action, window, cx),
    }
}

/// Cut, copy and paste (also as links), and copying paths as text.
fn execute_clipboard_action(
    ws: &mut Workspace,
    action: ClipboardAction,
    cx: &mut Context<Workspace>,
) {
    match action {
        ClipboardAction::CutSelected => ws.copy_or_cut_selected(true, cx),
        ClipboardAction::CopySelected => ws.copy_or_cut_selected(false, cx),
        ClipboardAction::PasteInto(dir) => ws.paste_clipboard_into(dir, cx),
        ClipboardAction::PasteAsSymlink(dir) => {
            ws.paste_clipboard_as_links(dir, false, cx);
        }
        ClipboardAction::PasteAsHardlink(dir) => {
            ws.paste_clipboard_as_links(dir, true, cx);
        }
        ClipboardAction::CopyPaths(paths) => ws.copy_paths_to_clipboard(&paths, cx),
    }
}

/// Creating, renaming, linking, compressing and extracting items.
fn execute_item_action(
    ws: &mut Workspace,
    action: ItemAction,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match action {
        ItemAction::CreateSymlinkHere(target) => {
            ws.create_link_beside(target, false, cx);
        }
        ItemAction::CreateHardlinkHere(target) => {
            ws.create_link_beside(target, true, cx);
        }
        ItemAction::RenameEntry(path, current) => {
            ws.open_rename_prompt(path, current, window, cx);
        }
        ItemAction::BulkRename => ws.open_bulk_rename_for_pane(window, cx),
        ItemAction::CompressToZip => ws.compress_selected_to_zip(cx),
        ItemAction::ExtractArchiveHere(archive_path) => {
            ws.extract_archive_beside(archive_path, Vec::new(), cx);
        }
        ItemAction::ExtractArchiveSelection(archive_path, inner_path) => {
            let mut inner_paths = ws.selected_archive_inner_paths(&archive_path);
            if !inner_paths.iter().any(|p| p == &inner_path) {
                inner_paths = vec![inner_path];
            }
            ws.extract_archive_beside(archive_path, inner_paths, cx);
        }
        ItemAction::NewFolder(dir) => ws.open_new_folder_prompt(dir, window, cx),
        ItemAction::GroupIntoNewFolder(parent, sources) => {
            ws.open_group_into_new_folder_prompt(parent, sources, window, cx);
        }
        ItemAction::NewFile(dir) => ws.open_new_file_prompt(dir, window, cx),
    }
}

/// Sidebar items and sections.
fn execute_sidebar_action(
    ws: &mut Workspace,
    action: SidebarAction,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match action {
        SidebarAction::UnmountVolume { mount_point, eject } => {
            ws.unmount_volume_at(mount_point, eject, window, cx);
        }
        SidebarAction::PinFolder(path) => ws.pin_folder(path, cx),
        SidebarAction::UnpinFolder(path) => ws.unpin_folder(&path, cx),
        SidebarAction::HideQuickAccess(kind) => ws.hide_quick_access(kind, cx),
        SidebarAction::ToggleSidebarSectionCollapsed(sec) => {
            ws.toggle_sidebar_section_collapsed(sec, cx);
        }
        SidebarAction::HideSidebarSection(sec) => ws.toggle_sidebar_section_visible(sec, cx),
        SidebarAction::OpenSidebarSettings => {
            ws.open_settings_category(SettingsCategory::Interface, cx);
        }
    }
}

/// The disk analyzer's items.
fn execute_disk_action(
    ws: &mut Workspace,
    action: DiskAction,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match action {
        DiskAction::ShowInPane(nid) => {
            ws.show_disk_node_in_pane(nid, window, cx);
        }
        DiskAction::OpenItem(nid) => {
            ws.open_disk_node_item(nid, window, cx);
        }
        DiskAction::ZoomIn(nid) => {
            ws.set_disk_treemap_root(nid, cx);
            ws.select_disk_node(nid, true, cx);
        }
        DiskAction::ZoomOut => {
            ws.disk_treemap_zoom_up(cx);
        }
        DiskAction::PromptTrash(nid) => {
            ws.prompt_trash_disk_node(nid, cx);
        }
        DiskAction::PromptPermanentDelete(nid) => {
            ws.prompt_permanent_delete_disk_node(nid, cx);
        }
    }
}
