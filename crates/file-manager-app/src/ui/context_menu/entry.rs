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

    if ws.settings.show_tabs
        && let Some(nav_target) = new_tab_target(entry)
    {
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
            MenuAction::Clipboard(ClipboardAction::CopyPaths(vec![
                archive_path.join(inner_path),
            ])),
        ));
    }
    rows
}

fn append_custom_script_rows(
    rows: &mut Vec<MenuRow>,
    ws: &Workspace,
    path_buf: &std::path::Path,
    selected_paths: &[PathBuf],
    is_dir: bool,
) {
    let matching_scripts = matching_custom_scripts(ws, selected_paths);
    if matching_scripts.is_empty() {
        return;
    }
    let script_cwd = if is_dir {
        path_buf.to_path_buf()
    } else {
        path_buf
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| path_buf.to_path_buf())
    };
    rows.push(MenuRow::Separator);
    for script in matching_scripts {
        let label: SharedString = format!("Script: {}", script.name).into();
        rows.push(MenuRow::item(
            "ctx-custom-script",
            label,
            LucideIcon::Terminal,
            MenuAction::RunCustomScript(
                Box::new(script),
                script_cwd.clone(),
                selected_paths.to_vec(),
            ),
        ));
    }
}

/// The custom user scripts (`[[scripts]]` in config.toml + `<config_dir>/scripts/`) that accept
/// the selection: its files, folders and lowercase extensions.
fn matching_custom_scripts(ws: &Workspace, selected_paths: &[PathBuf]) -> Vec<CustomScript> {
    let has_files = selected_paths.iter().any(|p| p.is_file());
    let has_folders = selected_paths.iter().any(|p| p.is_dir());
    let selected_exts = selected_extensions(selected_paths);
    ws.all_custom_scripts()
        .into_iter()
        .filter(|s| s.matches_selection(false, has_files, has_folders, &selected_exts))
        .collect()
}

/// One lowercase extension per selected item, empty for an item without one, so a script
/// limited to some extensions is not offered when any item lacks them.
fn selected_extensions(selected_paths: &[PathBuf]) -> Vec<String> {
    selected_paths
        .iter()
        .map(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default()
        })
        .collect()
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
        .shortcut("Del")
        .danger(),
    );
    rows.push(
        MenuRow::item(
            "ctx-perm-del",
            "Delete Permanently...",
            IconName::Delete,
            MenuAction::PermanentDeleteSelected,
        )
        .shortcut("Shift+Del")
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
    let path_buf = path.to_path_buf();
    let mut selected_paths = ws.selected_local_paths();
    if selected_paths.is_empty() {
        selected_paths.push(path_buf.clone());
    }

    if is_archive_file {
        rows.push(MenuRow::item(
            "ctx-extract-here",
            "Extract Archive Here",
            LucideIcon::Download,
            MenuAction::Item(ItemAction::ExtractArchiveHere(path_buf.clone())),
        ));
    }
    rows.push(MenuRow::Separator);
    append_clipboard_rows(rows, &path_buf, is_dir);
    append_rename_rows(rows, entry, &path_buf, &selected_paths);
    append_path_rows(rows, &path_buf, &selected_paths, is_dir);
    append_file_tool_rows(rows, &path_buf, is_dir);
    append_custom_script_rows(rows, ws, &path_buf, &selected_paths, is_dir);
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
        .shortcut("Ctrl+X"),
    );
    rows.push(
        MenuRow::item(
            "ctx-copy",
            "Copy",
            LucideIcon::Copy,
            MenuAction::Clipboard(ClipboardAction::CopySelected),
        )
        .shortcut("Ctrl+C"),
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
    entry: &FileEntry,
    path_buf: &std::path::Path,
    selected_paths: &[PathBuf],
) {
    rows.push(
        MenuRow::item(
            "ctx-rename",
            "Rename",
            LucideIcon::Pencil,
            MenuAction::Item(ItemAction::RenameEntry(
                path_buf.to_path_buf(),
                entry.name.clone(),
            )),
        )
        .shortcut("F2"),
    );
    rows.push(
        MenuRow::item(
            "ctx-bulk-rename",
            "Bulk Rename...",
            LucideIcon::Pencil,
            MenuAction::Item(ItemAction::BulkRename),
        )
        .shortcut("Ctrl+Shift+R"),
    );
    if let Some(parent_dir) = shared_parent(selected_paths) {
        rows.push(MenuRow::item(
            "ctx-group-new-folder",
            label_with_count("New Folder with Selection", selected_paths.len()),
            LucideIcon::FolderPlus,
            MenuAction::Item(ItemAction::GroupIntoNewFolder(
                parent_dir,
                selected_paths.to_vec(),
            )),
        ));
    }
}

/// Compress to ZIP, Copy Path(s), Create Symlink Here, and Create Hardlink Here for a file.
fn append_path_rows(
    rows: &mut Vec<MenuRow>,
    path_buf: &std::path::Path,
    selected_paths: &[PathBuf],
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
        MenuAction::Clipboard(ClipboardAction::CopyPaths(selected_paths.to_vec())),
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
    use file_manager_core::ScriptTarget;

    #[test]
    fn shared_parent_requires_one_folder() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(shared_parent(&[p("/a/x"), p("/a/y")]), Some(p("/a")));
        assert_eq!(shared_parent(&[p("/a/x"), p("/b/y")]), None);
        assert_eq!(shared_parent(&[p("/a/x")]), Some(p("/a")));
        assert_eq!(shared_parent(&[]), None);
    }

    /// A png-only script is offered for pngs, not for a selection that adds a file without an
    /// extension.
    #[test]
    fn an_item_without_an_extension_fails_an_extension_limited_script() {
        let png_only = CustomScript {
            name: "Optimize".to_string(),
            command: "oxipng".to_string(),
            args: Vec::new(),
            extensions: vec!["png".to_string()],
            target: ScriptTarget::Files,
            terminal: false,
            confirm: false,
        };
        let offered = |names: &[&str]| {
            let paths: Vec<PathBuf> = names.iter().map(PathBuf::from).collect();
            png_only.matches_selection(false, true, false, &selected_extensions(&paths))
        };
        assert!(offered(&["/a/x.png", "/a/Y.PNG"]));
        assert!(!offered(&["/a/x.png", "/a/README"]));
    }
}
