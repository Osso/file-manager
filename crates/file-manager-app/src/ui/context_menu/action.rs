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
        MenuAction::OpenWith(path) => ws.open_with_for(&path, cx),
        MenuAction::QuickLook => ws.toggle_quicklook(cx),
        MenuAction::OpenNewTab(loc) => ws.open_new_tab(loc, window, cx),
        MenuAction::OpenOppositePane(loc) => ws.open_in_opposite_pane(loc, window, cx),
        MenuAction::CutSelected(side) => ws.copy_or_cut_selected(side, true, window, cx),
        MenuAction::CopySelected(side) => ws.copy_or_cut_selected(side, false, window, cx),
        MenuAction::PasteInto(dir) => ws.paste_clipboard_into(dir, window, cx),
        MenuAction::PasteAsSymlink(side, dir) => {
            ws.paste_clipboard_as_links(side, dir, false, window, cx);
        }
        MenuAction::PasteAsHardlink(side, dir) => {
            ws.paste_clipboard_as_links(side, dir, true, window, cx);
        }
        MenuAction::CreateSymlinkHere(side, target) => {
            ws.create_link_beside(side, target, false, window, cx);
        }
        MenuAction::CreateHardlinkHere(side, target) => {
            ws.create_link_beside(side, target, true, window, cx);
        }
        MenuAction::SetGroupBy(side, group_by) => ws.set_pane_group_by(side, group_by, cx),
        MenuAction::RenameEntry(side, path, current) => {
            ws.open_rename_prompt(side, path, current, window, cx);
        }
        MenuAction::BulkRename(side) => ws.open_bulk_rename_for_pane(side, window, cx),
        MenuAction::CompressToZip(side) => ws.compress_selected_to_zip(side, window, cx),
        MenuAction::ExtractArchiveHere(archive_path) => {
            ws.extract_archive_here(archive_path, window, cx);
        }
        MenuAction::ExtractArchiveSelection(side, archive_path, inner_path) => {
            let mut inner_paths = ws.selected_archive_inner_paths(side, &archive_path);
            if !inner_paths.iter().any(|p| p == &inner_path) {
                inner_paths = vec![inner_path];
            }
            ws.extract_archive_item_to_target(archive_path, inner_paths, window, cx);
        }
        MenuAction::ComputeChecksums => ws.compute_checksums_for_selection(cx),
        MenuAction::CheckFileLocks => ws.check_locks_for_selection(cx),
        MenuAction::NewFolder(side, dir) => ws.open_new_folder_prompt(side, dir, window, cx),
        MenuAction::GroupIntoNewFolder(side, parent, sources) => {
            ws.open_group_into_new_folder_prompt(side, parent, sources, window, cx);
        }
        MenuAction::NewFile(side, dir) => ws.open_new_file_prompt(side, dir, window, cx),
        MenuAction::CopyPath(text) => ws.copy_path_to_clipboard(&text, cx),
        MenuAction::CopyPaths(paths) => ws.copy_paths_to_clipboard(&paths, cx),
        MenuAction::OpenTerminal(path) => ws.open_terminal_at(&path, cx),
        MenuAction::OpenEditor(path) => ws.open_editor_at(&path, cx),
        MenuAction::RunCustomScript(script, cwd, selected) => {
            ws.run_custom_script_action(*script, cwd, selected, cx);
        }
        MenuAction::PinFolder(path) => ws.pin_folder(path, cx),
        MenuAction::ShowWindowsMenu(paths) => ws.show_native_windows_menu(paths, cx),
        MenuAction::ShowWindowsBgMenu(dir) => ws.show_native_windows_bg_menu(dir, cx),
        MenuAction::RevealInWindowsExplorer(path) => ws.reveal_in_windows_explorer(&path, cx),
        MenuAction::ShowProperties(path) => ws.show_properties_for(&path, cx),
        MenuAction::TrashSelected(side) => ws.trash_selected(side, window, cx),
        MenuAction::PermanentDeleteSelected(side) => ws.prompt_permanent_delete(side, cx),
        MenuAction::RefreshPane(side) => ws.refresh_pane(side, window, cx),
        MenuAction::HideQuickAccess(kind) => ws.hide_quick_access(kind, cx),
        MenuAction::ToggleSidebarSectionCollapsed(sec) => {
            ws.toggle_sidebar_section_collapsed(sec, cx);
        }
        MenuAction::HideSidebarSection(sec) => ws.toggle_sidebar_section_visible(sec, cx),
        MenuAction::OpenSidebarSettings => {
            ws.open_settings_category(SettingsCategory::Interface, window, cx);
        }
        MenuAction::AnalyzeDiskTarget(target) => {
            ws.open_disk_analyzer(Some(target), ws.settings.show_tabs, window, cx);
        }
        MenuAction::DiskRevealInExplorer(nid) => {
            ws.reveal_disk_node_in_explorer(nid, window, cx);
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
