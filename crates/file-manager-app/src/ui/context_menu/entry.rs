//! File and archive entry context menu rows.

use super::*;
use crate::ui::workspace::new_tab_target;

pub(super) fn build_entry_rows(ws: &Workspace, entry: &FileEntry) -> Vec<MenuRow> {
    let mut rows = Vec::new();
    let is_dir = entry.is_dir();
    let is_archive_file = !is_dir
        && entry
            .location
            .as_local_path()
            .is_some_and(file_manager_vfs::archive::is_supported_archive);
    rows.push(
        MenuRow::item(
            "ctx-open",
            if is_archive_file {
                "Browse Archive"
            } else {
                "Open"
            },
            if is_archive_file {
                LucideIcon::FileArchive
            } else if is_dir {
                LucideIcon::FolderOpen
            } else {
                LucideIcon::ExternalLink
            },
            MenuAction::OpenEntry(entry.location.clone(), is_dir),
        )
        .shortcut("Enter"),
    );
    if !is_dir && let Some(local_path) = entry.location.as_local_path() {
        rows.push(MenuRow::item(
            "ctx-open-with",
            "Open With...",
            LucideIcon::LayoutGrid,
            MenuAction::OpenWith(local_path.to_path_buf()),
        ));
    }
    rows.push(
        MenuRow::item(
            "ctx-quicklook",
            "QuickLook Preview",
            LucideIcon::Eye,
            MenuAction::QuickLook,
        )
        .shortcut("Space"),
    );

    if let Some(nav_target) = new_tab_target(entry) {
        rows.push(MenuRow::item(
            "ctx-open-tab",
            "Open in New Tab",
            LucideIcon::Plus,
            MenuAction::OpenNewTab(nav_target),
        ));
    }

    if let Some(path) = entry.location.as_local_path() {
        append_local_entry_rows(&mut rows, ws, entry, path, is_dir, is_archive_file);
    } else if let Location::Archive {
        archive_path,
        inner_path,
    } = &entry.location
    {
        rows.push(MenuRow::Separator);
        rows.push(MenuRow::item(
            "ctx-arch-extract",
            "Extract Item(s)",
            LucideIcon::Download,
            MenuAction::Item(ItemAction::ExtractArchiveSelection(
                archive_path.clone(),
                inner_path.clone(),
            )),
        ));
        rows.push(MenuRow::item(
            "ctx-arch-copy-path",
            "Copy Path",
            LucideIcon::Link,
            MenuAction::Clipboard(ClipboardAction::CopyPaths(
                [archive_path.join(inner_path.as_path())].into(),
            )),
        ));
    }
    rows
}

fn append_delete_rows(rows: &mut Vec<MenuRow>) {
    rows.push(MenuRow::Separator);
    rows.push(
        MenuRow::item(
            "ctx-trash",
            "Move to Trash",
            IconName::Delete,
            MenuAction::TrashSelected,
        )
        .shortcut_of("trash")
        .danger(),
    );
    rows.push(
        MenuRow::item(
            "ctx-perm-del",
            "Delete Permanently...",
            IconName::Delete,
            MenuAction::PermanentDeleteSelected,
        )
        .shortcut_of("delete_permanently")
        .danger(),
    );
}

fn append_file_tool_rows(rows: &mut Vec<MenuRow>, path_buf: &std::path::Path, is_dir: bool) {
    rows.push(MenuRow::Separator);
    rows.push(MenuRow::item(
        "ctx-terminal",
        "Open Terminal Here",
        LucideIcon::Terminal,
        MenuAction::OpenTerminal(path_buf.to_path_buf()),
    ));
    rows.push(MenuRow::item(
        "ctx-editor",
        "Open in Editor",
        LucideIcon::Code,
        MenuAction::OpenEditor(path_buf.to_path_buf()),
    ));
    if is_dir {
        rows.push(MenuRow::item(
            "ctx-analyze-folder",
            "Analyze Folder Space",
            LucideIcon::HardDrive,
            MenuAction::AnalyzeDiskTarget(DiskScanTarget::Folder(path_buf.to_path_buf())),
        ));
        rows.push(MenuRow::item(
            "ctx-pin",
            "Pin to Sidebar",
            LucideIcon::Pin,
            MenuAction::Sidebar(SidebarAction::PinFolder(path_buf.to_path_buf())),
        ));
    }
}

fn append_local_entry_rows(
    rows: &mut Vec<MenuRow>,
    ws: &Workspace,
    entry: &FileEntry,
    path: &std::path::Path,
    is_dir: bool,
    is_archive_file: bool,
) {
    let mut selected_paths = ws.selected_local_paths();
    if selected_paths.is_empty() {
        selected_paths.push(path.to_path_buf());
    }
    // Both actions use the same selection from this menu build, in visible order.
    let selected_paths: Rc<[PathBuf]> = selected_paths.into();

    if is_archive_file {
        rows.push(MenuRow::item(
            "ctx-extract-here",
            "Extract Archive Here",
            LucideIcon::Download,
            MenuAction::Item(ItemAction::ExtractArchiveHere(path.to_path_buf())),
        ));
    }
    rows.push(MenuRow::Separator);
    append_clipboard_rows(rows, path, is_dir);
    append_rename_rows(rows, &entry.name, path, selected_paths.clone());
    append_path_rows(rows, path, selected_paths, is_dir);
    append_file_tool_rows(rows, path, is_dir);
    append_delete_rows(rows);
}

/// Cut, Copy, and Paste Into Folder for a folder.
fn append_clipboard_rows(rows: &mut Vec<MenuRow>, path_buf: &std::path::Path, is_dir: bool) {
    rows.push(
        MenuRow::item(
            "ctx-cut",
            "Cut",
            LucideIcon::Scissors,
            MenuAction::Clipboard(ClipboardAction::CutSelected),
        )
        .shortcut_of("cut"),
    );
    rows.push(
        MenuRow::item(
            "ctx-copy",
            "Copy",
            LucideIcon::Copy,
            MenuAction::Clipboard(ClipboardAction::CopySelected),
        )
        .shortcut_of("copy"),
    );
    if is_dir {
        rows.push(MenuRow::item(
            "ctx-paste-into",
            "Paste Into Folder",
            LucideIcon::Clipboard,
            MenuAction::Clipboard(ClipboardAction::PasteInto(path_buf.to_path_buf())),
        ));
    }
}

/// Rename, Bulk Rename, and New Folder with Selection when the selection shares one folder.
fn append_rename_rows(
    rows: &mut Vec<MenuRow>,
    name: &str,
    path_buf: &std::path::Path,
    selected_paths: Rc<[PathBuf]>,
) {
    rows.push(
        MenuRow::item(
            "ctx-rename",
            "Rename",
            LucideIcon::Pencil,
            MenuAction::Item(ItemAction::RenameEntry(
                path_buf.to_path_buf(),
                name.to_owned(),
            )),
        )
        .shortcut_of("rename"),
    );
    rows.push(
        MenuRow::item(
            "ctx-bulk-rename",
            "Bulk Rename...",
            LucideIcon::Pencil,
            MenuAction::Item(ItemAction::BulkRename),
        )
        .shortcut_of("bulk_rename"),
    );
    if let Some(parent_dir) = shared_parent(&selected_paths) {
        rows.push(MenuRow::item(
            "ctx-group-new-folder",
            label_with_count("New Folder with Selection", selected_paths.len()),
            LucideIcon::FolderPlus,
            MenuAction::Item(ItemAction::GroupIntoNewFolder(parent_dir, selected_paths)),
        ));
    }
}

/// Compress to ZIP, Copy Path(s), Create Symlink Here, and Create Hardlink Here for a file.
fn append_path_rows(
    rows: &mut Vec<MenuRow>,
    path_buf: &std::path::Path,
    selected_paths: Rc<[PathBuf]>,
    is_dir: bool,
) {
    let count = selected_paths.len();
    rows.push(MenuRow::item(
        "ctx-compress-zip",
        "Compress to ZIP",
        LucideIcon::FileArchive,
        MenuAction::Item(ItemAction::CompressToZip),
    ));
    rows.push(MenuRow::item(
        "ctx-copy-path",
        if count > 1 {
            label_with_count("Copy Paths", count)
        } else {
            "Copy Path".into()
        },
        LucideIcon::Link,
        MenuAction::Clipboard(ClipboardAction::CopyPaths(selected_paths)),
    ));
    rows.push(MenuRow::item(
        "ctx-create-symlink",
        "Create Symlink Here",
        LucideIcon::Link,
        MenuAction::Item(ItemAction::CreateSymlinkHere(path_buf.to_path_buf())),
    ));
    if !is_dir {
        rows.push(MenuRow::item(
            "ctx-create-hardlink",
            "Create Hardlink Here",
            LucideIcon::Link,
            MenuAction::Item(ItemAction::CreateHardlinkHere(path_buf.to_path_buf())),
        ));
    }
}

/// The folder holding every path, or `None` when they are in different folders.
fn shared_parent(paths: &[PathBuf]) -> Option<PathBuf> {
    let parent = paths.first()?.parent()?;
    paths
        .iter()
        .all(|p| p.parent() == Some(parent))
        .then(|| parent.to_path_buf())
}

/// `label` with the item count appended when more than one item is selected.
fn label_with_count(label: &str, count: usize) -> SharedString {
    if count > 1 {
        format!("{label} ({count})").into()
    } else {
        SharedString::from(label.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_and_group_keep_the_displayed_selection_order() {
        let paths = [PathBuf::from("/dir/b.txt"), PathBuf::from("/dir/a.txt")];
        let selected: Rc<[PathBuf]> = paths.clone().into();
        let mut rows = Vec::new();
        append_rename_rows(&mut rows, "b.txt", &paths[0], selected.clone());
        append_path_rows(&mut rows, &paths[0], selected, false);
        let mut actions = rows.into_iter().filter_map(|row| {
            let MenuRow::Item { label, action, .. } = row else {
                return None;
            };
            let files = match action {
                MenuAction::Item(ItemAction::GroupIntoNewFolder(parent, sources)) => {
                    assert_eq!(parent, PathBuf::from("/dir"));
                    sources
                }
                MenuAction::Clipboard(ClipboardAction::CopyPaths(files)) => files,
                _ => return None,
            };
            assert_eq!(&*files, &paths);
            Some(label.to_string())
        });
        assert_eq!(
            actions.next().as_deref(),
            Some("New Folder with Selection (2)")
        );
        assert_eq!(actions.next().as_deref(), Some("Copy Paths (2)"));
        assert_eq!(actions.next(), None);
    }

    #[test]
    fn shared_parent_requires_one_folder() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(shared_parent(&[p("/a/x"), p("/a/y")]), Some(p("/a")));
        assert_eq!(shared_parent(&[p("/a/x"), p("/b/y")]), None);
        assert_eq!(shared_parent(&[p("/a/x")]), Some(p("/a")));
        assert_eq!(shared_parent(&[]), None);
    }
}
