//! File and archive entry context menu rows.

use super::*;

pub(super) fn build_entry_rows(ws: &Workspace, side: &PaneSide, entry: &FileEntry) -> Vec<MenuRow> {
    let mut rows = Vec::new();
    let is_dir = entry.is_dir();
    let is_archive_file = !is_dir
        && entry
            .location
            .as_local_path()
            .is_some_and(file_manager_vfs::archive::is_supported_archive);
    rows.push(MenuRow::Item {
        id: "ctx-open",
        label: if is_archive_file {
            "Browse Archive".into()
        } else {
            "Open".into()
        },
        shortcut: Some("Enter"),
        icon: MenuIcon::Lucide(if is_archive_file {
            LucideIcon::FileArchive
        } else if is_dir {
            LucideIcon::FolderOpen
        } else {
            LucideIcon::ExternalLink
        }),
        danger: false,
        action: MenuAction::OpenEntry(entry.location.clone(), is_dir),
    });
    if !is_dir && let Some(local_path) = entry.location.as_local_path() {
        rows.push(MenuRow::Item {
            id: "ctx-open-with",
            label: "Open With...".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::LayoutGrid),
            danger: false,
            action: MenuAction::OpenWith(local_path.to_path_buf()),
        });
    }
    rows.push(MenuRow::Item {
        id: "ctx-quicklook",
        label: "QuickLook Preview".into(),
        shortcut: Some("Space"),
        icon: MenuIcon::Lucide(LucideIcon::Eye),
        danger: false,
        action: MenuAction::QuickLook,
    });

    if is_dir || is_archive_file {
        let nav_target = if is_archive_file && let Some(path) = entry.location.as_local_path() {
            Location::archive(path, "")
        } else {
            entry.location.clone()
        };
        if ws.settings.show_tabs {
            rows.push(MenuRow::Item {
                id: "ctx-open-tab",
                label: "Open in New Tab".into(),
                shortcut: None,
                icon: MenuIcon::Lucide(LucideIcon::Plus),
                danger: false,
                action: MenuAction::OpenNewTab(nav_target.clone()),
            });
        }
        rows.push(MenuRow::Item {
            id: "ctx-open-split",
            label: "Open in Split Pane".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Columns2),
            danger: false,
            action: MenuAction::OpenOppositePane(nav_target),
        });
    }

    if let Some(path) = entry.location.as_local_path() {
        let path_buf = path.to_path_buf();
        let mut selected_paths = ws.selected_local_paths(*side);
        if selected_paths.is_empty() {
            selected_paths.push(path_buf.clone());
        }

        if is_archive_file {
            rows.push(MenuRow::Item {
                id: "ctx-extract-here",
                label: "Extract Archive Here".into(),
                shortcut: None,
                icon: MenuIcon::Lucide(LucideIcon::Download),
                danger: false,
                action: MenuAction::ExtractArchiveHere(path_buf.clone()),
            });
        }

        rows.push(MenuRow::Separator);
        rows.push(MenuRow::Item {
            id: "ctx-cut",
            label: "Cut".into(),
            shortcut: Some("Ctrl+X"),
            icon: MenuIcon::Lucide(LucideIcon::Scissors),
            danger: false,
            action: MenuAction::CutSelected(*side),
        });
        rows.push(MenuRow::Item {
            id: "ctx-copy",
            label: "Copy".into(),
            shortcut: Some("Ctrl+C"),
            icon: MenuIcon::Lucide(LucideIcon::Copy),
            danger: false,
            action: MenuAction::CopySelected(*side),
        });
        if is_dir {
            rows.push(MenuRow::Item {
                id: "ctx-paste-into",
                label: "Paste Into Folder".into(),
                shortcut: None,
                icon: MenuIcon::Lucide(LucideIcon::Clipboard),
                danger: false,
                action: MenuAction::PasteInto(path_buf.clone()),
            });
        }
        rows.push(MenuRow::Item {
            id: "ctx-rename",
            label: "Rename".into(),
            shortcut: Some("F2"),
            icon: MenuIcon::Lucide(LucideIcon::Pencil),
            danger: false,
            action: MenuAction::RenameEntry(*side, path_buf.clone(), entry.name.clone()),
        });
        rows.push(MenuRow::Item {
            id: "ctx-bulk-rename",
            label: "Bulk Rename...".into(),
            shortcut: Some("Ctrl+Shift+R"),
            icon: MenuIcon::Lucide(LucideIcon::Pencil),
            danger: false,
            action: MenuAction::BulkRename(*side),
        });
        let common_parent = selected_paths
            .first()
            .and_then(|p| p.parent())
            .filter(|parent| {
                selected_paths
                    .iter()
                    .all(|p| p.parent().is_some_and(|other| other == *parent))
            })
            .map(std::path::Path::to_path_buf);
        if let Some(parent_dir) = common_parent {
            rows.push(MenuRow::Item {
                id: "ctx-group-new-folder",
                label: if selected_paths.len() > 1 {
                    format!("New Folder with Selection ({})", selected_paths.len()).into()
                } else {
                    "New Folder with Selection".into()
                },
                shortcut: None,
                icon: MenuIcon::Lucide(LucideIcon::FolderPlus),
                danger: false,
                action: MenuAction::GroupIntoNewFolder(*side, parent_dir, selected_paths.clone()),
            });
        }
        rows.push(MenuRow::Item {
            id: "ctx-compress-zip",
            label: "Compress to ZIP".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::FileArchive),
            danger: false,
            action: MenuAction::CompressToZip(*side),
        });
        rows.push(MenuRow::Item {
            id: "ctx-copy-path",
            label: if selected_paths.len() > 1 {
                format!("Copy Paths ({})", selected_paths.len()).into()
            } else {
                "Copy Path".into()
            },
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Link),
            danger: false,
            action: MenuAction::CopyPaths(selected_paths.clone()),
        });
        rows.push(MenuRow::Item {
            id: "ctx-create-symlink",
            label: "Create Symlink Here".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Link),
            danger: false,
            action: MenuAction::CreateSymlinkHere(*side, path_buf.clone()),
        });
        if !is_dir {
            rows.push(MenuRow::Item {
                id: "ctx-create-hardlink",
                label: "Create Hardlink Here".into(),
                shortcut: None,
                icon: MenuIcon::Lucide(LucideIcon::Link),
                danger: false,
                action: MenuAction::CreateHardlinkHere(*side, path_buf.clone()),
            });
        }

        if !is_dir {
            rows.push(MenuRow::Separator);
            rows.push(MenuRow::Item {
                id: "ctx-checksums",
                label: "Compute Checksums".into(),
                shortcut: None,
                icon: MenuIcon::Lucide(LucideIcon::ShieldCheck),
                danger: false,
                action: MenuAction::ComputeChecksums,
            });
            rows.push(MenuRow::Item {
                id: "ctx-file-locks",
                label: "Check File Locks".into(),
                shortcut: None,
                icon: MenuIcon::Lucide(LucideIcon::TriangleAlert),
                danger: false,
                action: MenuAction::CheckFileLocks,
            });
        }

        rows.push(MenuRow::Separator);
        rows.push(MenuRow::Item {
            id: "ctx-terminal",
            label: "Open Terminal Here".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Terminal),
            danger: false,
            action: MenuAction::OpenTerminal(path_buf.clone()),
        });
        rows.push(MenuRow::Item {
            id: "ctx-editor",
            label: "Open in Editor".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Code),
            danger: false,
            action: MenuAction::OpenEditor(path_buf.clone()),
        });
        if is_dir {
            rows.push(MenuRow::Item {
                id: "ctx-analyze-folder",
                label: "Analyze Folder Space".into(),
                shortcut: None,
                icon: MenuIcon::Lucide(LucideIcon::HardDrive),
                danger: false,
                action: MenuAction::AnalyzeDiskTarget(DiskScanTarget::Folder(path_buf.clone())),
            });
            rows.push(MenuRow::Item {
                id: "ctx-pin",
                label: "Pin to Sidebar".into(),
                shortcut: None,
                icon: MenuIcon::Lucide(LucideIcon::Pin),
                danger: false,
                action: MenuAction::PinFolder(path_buf.clone()),
            });
        }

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
            path_buf.clone()
        } else {
            path_buf
                .parent()
                .map(std::path::Path::to_path_buf)
                .unwrap_or_else(|| path_buf.clone())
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
                rows.push(MenuRow::Item {
                    id: "ctx-custom-script",
                    label,
                    shortcut: None,
                    icon: MenuIcon::Lucide(LucideIcon::Terminal),
                    danger: false,
                    action: MenuAction::RunCustomScript(
                        Box::new(script),
                        script_cwd.clone(),
                        selected_paths.clone(),
                    ),
                });
            }
        }

        rows.push(MenuRow::Separator);
        if cfg!(target_os = "windows") {
            rows.push(MenuRow::Item {
                id: "ctx-win-shell-menu",
                label: "Show Windows Menu".into(),
                shortcut: Some(if ws.settings.native_context_menu_default {
                    "Right Click"
                } else {
                    "Shift+RClick"
                }),
                icon: MenuIcon::Lucide(LucideIcon::ExternalLink),
                danger: false,
                action: MenuAction::ShowWindowsMenu(selected_paths),
            });
        }
        rows.push(MenuRow::Item {
            id: "ctx-win-explorer",
            label: if cfg!(target_os = "windows") {
                "Reveal in Windows Explorer"
            } else {
                "Reveal in File Manager"
            }
            .into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Folder),
            danger: false,
            action: MenuAction::RevealInWindowsExplorer(path_buf.clone()),
        });
        if cfg!(target_os = "windows") {
            rows.push(MenuRow::Item {
                id: "ctx-props",
                label: "Properties".into(),
                shortcut: None,
                icon: MenuIcon::Lucide(LucideIcon::Settings),
                danger: false,
                action: MenuAction::ShowProperties(path_buf),
            });
        }

        rows.push(MenuRow::Separator);
        rows.push(MenuRow::Item {
            id: "ctx-trash",
            label: if cfg!(target_os = "windows") {
                "Move to Recycle Bin"
            } else {
                "Move to Trash"
            }
            .into(),
            shortcut: Some("Del"),
            icon: MenuIcon::Kit(IconName::Delete),
            danger: true,
            action: MenuAction::TrashSelected(*side),
        });
        rows.push(MenuRow::Item {
            id: "ctx-perm-del",
            label: "Delete Permanently...".into(),
            shortcut: Some("Shift+Del"),
            icon: MenuIcon::Kit(IconName::Delete),
            danger: true,
            action: MenuAction::PermanentDeleteSelected(*side),
        });
    } else if let Location::Archive {
        archive_path,
        inner_path,
    } = &entry.location
    {
        rows.push(MenuRow::Separator);
        rows.push(MenuRow::Item {
            id: "ctx-arch-extract",
            label: "Extract Item(s)".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Download),
            danger: false,
            action: MenuAction::ExtractArchiveSelection(
                *side,
                archive_path.clone(),
                inner_path.clone(),
            ),
        });
        rows.push(MenuRow::Item {
            id: "ctx-arch-copy-path",
            label: "Copy Path".into(),
            shortcut: None,
            icon: MenuIcon::Lucide(LucideIcon::Link),
            danger: false,
            action: MenuAction::CopyPath(entry.location.display_path()),
        });
    }
    rows
}
