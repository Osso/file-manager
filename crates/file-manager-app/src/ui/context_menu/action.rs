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
        MenuAction::OpenWith(path) => ws.open_with_for(&path),
        MenuAction::QuickLook => ws.toggle_quicklook(cx),
        MenuAction::OpenNewTab(loc) => ws.open_new_tab(loc, window, cx),
        MenuAction::CutSelected => ws.copy_or_cut_selected(true, cx),
        MenuAction::CopySelected => ws.copy_or_cut_selected(false, cx),
        MenuAction::PasteInto(dir) => ws.paste_clipboard_into(dir, cx),
        MenuAction::PasteAsSymlink(dir) => {
            ws.paste_clipboard_as_links(dir, false, cx);
        }
        MenuAction::PasteAsHardlink(dir) => {
            ws.paste_clipboard_as_links(dir, true, cx);
        }
        MenuAction::CreateSymlinkHere(target) => {
            ws.create_link_beside(target, false, cx);
        }
        MenuAction::CreateHardlinkHere(target) => {
            ws.create_link_beside(target, true, cx);
        }
        MenuAction::SetGroupBy(group_by) => ws.set_pane_group_by(group_by, cx),
        MenuAction::RenameEntry(path, current) => {
            ws.open_rename_prompt(path, current, window, cx);
        }
        MenuAction::BulkRename => ws.open_bulk_rename_for_pane(window, cx),
        MenuAction::CompressToZip => ws.compress_selected_to_zip(cx),
        MenuAction::ExtractArchiveHere(archive_path) => {
            ws.extract_archive_beside(archive_path, Vec::new(), cx);
        }
        MenuAction::ExtractArchiveSelection(archive_path, inner_path) => {
            let mut inner_paths = ws.selected_archive_inner_paths(&archive_path);
            if !inner_paths.iter().any(|p| p == &inner_path) {
                inner_paths = vec![inner_path];
            }
            ws.extract_archive_beside(archive_path, inner_paths, cx);
        }
        MenuAction::NewFolder(dir) => ws.open_new_folder_prompt(dir, window, cx),
        MenuAction::GroupIntoNewFolder(parent, sources) => {
            ws.open_group_into_new_folder_prompt(parent, sources, window, cx);
        }
        MenuAction::NewFile(dir) => ws.open_new_file_prompt(dir, window, cx),
        MenuAction::CopyPath(text) => ws.copy_path_to_clipboard(&text, cx),
        MenuAction::CopyPaths(paths) => ws.copy_paths_to_clipboard(&paths, cx),
        MenuAction::OpenTerminal(path) => ws.open_terminal_at(&path),
        MenuAction::UnmountVolume { mount_point, eject } => {
            ws.unmount_volume_at(mount_point, eject, window, cx);
        }
        MenuAction::OpenEditor(path) => ws.open_editor_at(&path),
        MenuAction::RunCustomScript(script, cwd, selected) => {
            ws.run_custom_script_action(*script, cwd, selected, cx);
        }
        MenuAction::PinFolder(path) => ws.pin_folder(path, cx),
        MenuAction::TrashSelected => ws.trash_selected(cx),
        MenuAction::PermanentDeleteSelected => ws.prompt_permanent_delete(cx),
        MenuAction::RefreshPane => ws.refresh_pane(cx),
        MenuAction::HideQuickAccess(kind) => ws.hide_quick_access(kind, cx),
        MenuAction::ToggleSidebarSectionCollapsed(sec) => {
            ws.toggle_sidebar_section_collapsed(sec, cx);
        }
        MenuAction::HideSidebarSection(sec) => ws.toggle_sidebar_section_visible(sec, cx),
        MenuAction::OpenSidebarSettings => {
            ws.open_settings_category(SettingsCategory::Interface, cx);
        }
        MenuAction::AnalyzeDiskTarget(target) => {
            ws.open_disk_analyzer(Some(target), ws.settings.show_tabs, window, cx);
        }
        MenuAction::DiskShowInPane(nid) => {
            ws.show_disk_node_in_pane(nid, window, cx);
        }
        MenuAction::DiskOpenItem(nid) => {
            ws.open_disk_node_item(nid, window, cx);
        }
        MenuAction::DiskZoomIn(nid) => {
            ws.set_disk_treemap_root(nid, cx);
            ws.select_disk_node(nid, true, cx);
        }
        MenuAction::DiskZoomOut => {
            ws.disk_treemap_zoom_up(cx);
        }
        MenuAction::DiskPromptTrash(nid) => {
            ws.prompt_trash_disk_node(nid, cx);
        }
        MenuAction::DiskPromptPermanentDelete(nid) => {
            ws.prompt_permanent_delete_disk_node(nid, cx);
        }
    }
}
