//! File and archive entry context menu rows.

use super::*;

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

    if is_dir || is_archive_file {
        let nav_target = if is_archive_file && let Some(path) = entry.location.as_local_path() {
            Location::archive(path, "")
        } else {
            entry.location.clone()
        };
        if ws.settings.show_tabs {
            rows.push(MenuRow::item(
                "ctx-open-tab",
                "Open in New Tab",
                LucideIcon::Plus,
                MenuAction::OpenNewTab(nav_target.clone()),
            ));
        }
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
            MenuAction::ExtractArchiveSelection(archive_path.clone(), inner_path.clone()),
        ));
        rows.push(MenuRow::item(
            "ctx-arch-copy-path",
            "Copy Path",
            LucideIcon::Link,
            MenuAction::CopyPath(entry.location.display_path()),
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
    // Matching custom user scripts (`[[scripts]]` in config.toml + `<config_dir>/scripts/`).
    let has_files = selected_paths.iter().any(|p| p.is_file());
    let has_folders = selected_paths.iter().any(|p| p.is_dir());
    let selected_exts: Vec<String> = selected_paths
        .iter()
        .filter_map(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
        })
        .collect();
    let script_cwd = if is_dir {
        path_buf.to_path_buf()
    } else {
        path_buf
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| path_buf.to_path_buf())
    };
    let matching_scripts: Vec<CustomScript> = ws
        .all_custom_scripts()
        .into_iter()
        .filter(|s| s.matches_selection(false, has_files, has_folders, &selected_exts))
        .collect();
    if !matching_scripts.is_empty() {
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
}

fn append_reveal_row(rows: &mut Vec<MenuRow>, path_buf: PathBuf) {
    rows.push(MenuRow::Separator);
    rows.push(MenuRow::item(
        "ctx-reveal",
        "Reveal in File Manager",
        LucideIcon::Folder,
        MenuAction::RevealInFileManager(path_buf),
    ));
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
            MenuAction::PinFolder(path_buf.to_path_buf()),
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
            MenuAction::ExtractArchiveHere(path_buf.clone()),
        ));
    }

    rows.push(MenuRow::Separator);
    rows.push(
        MenuRow::item(
            "ctx-cut",
            "Cut",
            LucideIcon::Scissors,
            MenuAction::CutSelected,
        )
        .shortcut("Ctrl+X"),
    );
    rows.push(
        MenuRow::item(
            "ctx-copy",
            "Copy",
            LucideIcon::Copy,
            MenuAction::CopySelected,
        )
        .shortcut("Ctrl+C"),
    );
    if is_dir {
        rows.push(MenuRow::item(
            "ctx-paste-into",
            "Paste Into Folder",
            LucideIcon::Clipboard,
            MenuAction::PasteInto(path_buf.clone()),
        ));
    }
    rows.push(
        MenuRow::item(
            "ctx-rename",
            "Rename",
            LucideIcon::Pencil,
            MenuAction::RenameEntry(path_buf.clone(), entry.name.clone()),
        )
        .shortcut("F2"),
    );
    rows.push(
        MenuRow::item(
            "ctx-bulk-rename",
            "Bulk Rename...",
            LucideIcon::Pencil,
            MenuAction::BulkRename,
        )
        .shortcut("Ctrl+Shift+R"),
    );
    let count = selected_paths.len();
    if let Some(parent_dir) = shared_parent(&selected_paths) {
        rows.push(MenuRow::item(
            "ctx-group-new-folder",
            label_with_count("New Folder with Selection", count),
            LucideIcon::FolderPlus,
            MenuAction::GroupIntoNewFolder(parent_dir, selected_paths.clone()),
        ));
    }
    rows.push(MenuRow::item(
        "ctx-compress-zip",
        "Compress to ZIP",
        LucideIcon::FileArchive,
        MenuAction::CompressToZip,
    ));
    rows.push(MenuRow::item(
        "ctx-copy-path",
        if count > 1 {
            label_with_count("Copy Paths", count)
        } else {
            "Copy Path".into()
        },
        LucideIcon::Link,
        MenuAction::CopyPaths(selected_paths.clone()),
    ));
    rows.push(MenuRow::item(
        "ctx-create-symlink",
        "Create Symlink Here",
        LucideIcon::Link,
        MenuAction::CreateSymlinkHere(path_buf.clone()),
    ));
    if !is_dir {
        rows.push(MenuRow::item(
            "ctx-create-hardlink",
            "Create Hardlink Here",
            LucideIcon::Link,
            MenuAction::CreateHardlinkHere(path_buf.clone()),
        ));
    }

    append_file_tool_rows(rows, &path_buf, is_dir);
    append_custom_script_rows(rows, ws, &path_buf, &selected_paths, is_dir);
    append_reveal_row(rows, path_buf);
    append_delete_rows(rows);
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
    fn shared_parent_requires_one_folder() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(shared_parent(&[p("/a/x"), p("/a/y")]), Some(p("/a")));
        assert_eq!(shared_parent(&[p("/a/x"), p("/b/y")]), None);
        assert_eq!(shared_parent(&[p("/a/x")]), Some(p("/a")));
        assert_eq!(shared_parent(&[]), None);
    }
}
