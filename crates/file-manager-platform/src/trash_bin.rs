//! Cross-platform Trash / Recycle Bin inspection, item restoration, and permanent purging
//! powered by `trash::os_limited` (Windows Recycle Bin & Linux Freedesktop Trash).

use std::path::PathBuf;

/// Lightweight display entry representing one item currently in the OS Trash / Recycle Bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashEntry {
    /// Platform-specific opaque identifier used to target exact items for restore/purge.
    pub id: String,
    pub name: String,
    pub original_parent: PathBuf,
    pub original_path: PathBuf,
    /// Deletion timestamp (Unix seconds).
    pub deleted_secs: i64,
}

/// Lists all items currently in the OS Trash / Recycle Bin, newest first.
pub fn list_trash_items() -> Result<Vec<TrashEntry>, String> {
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        let items =
            trash::os_limited::list().map_err(|e| format!("Failed listing Trash items: {e}"))?;
        let mut out: Vec<TrashEntry> = items
            .into_iter()
            .map(|item| {
                let original_path = item.original_path();
                TrashEntry {
                    id: item.id.to_string_lossy().into_owned(),
                    name: item.name.to_string_lossy().into_owned(),
                    original_parent: item.original_parent,
                    original_path,
                    deleted_secs: item.time_deleted,
                }
            })
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.deleted_secs));
        Ok(out)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err("Listing Trash items is not supported on this platform.".to_string())
    }
}

/// Restores matching Trash entries by their `id` back to their original locations.
pub fn restore_trash_items(ids: &[String]) -> Result<usize, String> {
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        if ids.is_empty() {
            return Ok(0);
        }
        let items = trash::os_limited::list()
            .map_err(|e| format!("Failed reading Trash for restore: {e}"))?;
        let matched: Vec<_> = items
            .into_iter()
            .filter(|it| {
                let id_str = it.id.to_string_lossy();
                ids.iter().any(|wanted| wanted == id_str.as_ref())
            })
            .collect();
        let count = matched.len();
        if count == 0 {
            return Ok(0);
        }
        trash::os_limited::restore_all(matched)
            .map_err(|e| format!("Failed restoring Trash item(s): {e}"))?;
        Ok(count)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = ids;
        Err("Restoring Trash items is not supported on this platform.".to_string())
    }
}

/// Restores all items currently in the OS Trash / Recycle Bin.
pub fn restore_all_trash_items() -> Result<usize, String> {
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        let items = trash::os_limited::list()
            .map_err(|e| format!("Failed reading Trash for restore: {e}"))?;
        let count = items.len();
        if count == 0 {
            return Ok(0);
        }
        trash::os_limited::restore_all(items)
            .map_err(|e| format!("Failed restoring Trash items: {e}"))?;
        Ok(count)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err("Restoring Trash items is not supported on this platform.".to_string())
    }
}

/// Permanently deletes matching Trash entries by their `id`.
pub fn purge_trash_items(ids: &[String]) -> Result<usize, String> {
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        if ids.is_empty() {
            return Ok(0);
        }
        let items = trash::os_limited::list()
            .map_err(|e| format!("Failed reading Trash for purge: {e}"))?;
        let matched: Vec<_> = items
            .into_iter()
            .filter(|it| {
                let id_str = it.id.to_string_lossy();
                ids.iter().any(|wanted| wanted == id_str.as_ref())
            })
            .collect();
        let count = matched.len();
        if count == 0 {
            return Ok(0);
        }
        trash::os_limited::purge_all(matched)
            .map_err(|e| format!("Failed purging Trash item(s): {e}"))?;
        Ok(count)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = ids;
        Err("Purging Trash items is not supported on this platform.".to_string())
    }
}

/// Progress of emptying the Trash: entries (files, links and folders) deleted so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmptyTrashProgress {
    pub done: u64,
    pub total: u64,
}

/// Permanently empties the Trash, reporting progress after every deleted entry.
/// Returns the number of trashed items removed.
pub fn empty_trash(on_progress: impl FnMut(EmptyTrashProgress)) -> Result<usize, String> {
    #[cfg(target_os = "linux")]
    {
        let items = trash::os_limited::list().map_err(|e| format!("Failed reading Trash: {e}"))?;
        // Freedesktop Trash: the id is `<trash>/info/<name>.trashinfo`, the data is
        // `<trash>/files/<name>`.
        let pairs: Vec<(PathBuf, PathBuf)> = items
            .iter()
            .filter_map(|item| {
                let info = PathBuf::from(&item.id);
                let trash_dir = info.parent()?.parent()?;
                let data = trash_dir.join("files").join(info.file_stem()?);
                Some((data, info))
            })
            .collect();
        remove_trees_counted(&pairs, on_progress)
            .map_err(|e| format!("Failed emptying Trash: {e}"))?;
        Ok(items.len())
    }
    #[cfg(target_os = "windows")]
    {
        let mut on_progress = on_progress;
        let items = trash::os_limited::list().map_err(|e| format!("Failed reading Trash: {e}"))?;
        let total = items.len() as u64;
        for (done, item) in items.into_iter().enumerate() {
            trash::os_limited::purge_all([item])
                .map_err(|e| format!("Failed emptying Trash: {e}"))?;
            on_progress(EmptyTrashProgress {
                done: done as u64 + 1,
                total,
            });
        }
        Ok(total as usize)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = on_progress;
        Err("Emptying Trash is not supported on this platform.".to_string())
    }
}

/// Deletes each `(data, info)` pair: the data tree depth-first, then the info file.
/// `on_progress` runs after every deleted data entry; `total` is counted up front.
#[cfg(target_os = "linux")]
fn remove_trees_counted(
    pairs: &[(PathBuf, PathBuf)],
    mut on_progress: impl FnMut(EmptyTrashProgress),
) -> std::io::Result<()> {
    let total = pairs.iter().map(|(data, _)| count_entries(data)).sum();
    let mut progress = EmptyTrashProgress { done: 0, total };
    for (data, info) in pairs {
        remove_tree(data, &mut |_| {
            progress.done += 1;
            on_progress(progress);
        })?;
        match std::fs::remove_file(info) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// Entries in the tree at `path` (itself included); symlinks are not followed.
#[cfg(target_os = "linux")]
fn count_entries(path: &std::path::Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    let children = if meta.is_dir() {
        std::fs::read_dir(path)
            .map(|dir| dir.flatten().map(|e| count_entries(&e.path())).sum())
            .unwrap_or(0)
    } else {
        0
    };
    1 + children
}

/// Removes the tree at `path` depth-first, calling `deleted` after each entry.
/// A missing path is not an error (the trash data may already be gone).
#[cfg(target_os = "linux")]
fn remove_tree(
    path: &std::path::Path,
    deleted: &mut dyn FnMut(&std::path::Path),
) -> std::io::Result<()> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if meta.is_dir() {
        for entry in std::fs::read_dir(path)? {
            remove_tree(&entry?.path(), deleted)?;
        }
        std::fs::remove_dir(path)?;
    } else {
        std::fs::remove_file(path)?;
    }
    deleted(path);
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn emptying_reports_every_deleted_entry_and_removes_info_files() {
        let root = std::env::temp_dir().join(format!("fm-trash-test-{}", std::process::id()));
        let (files, info) = (root.join("files"), root.join("info"));
        std::fs::create_dir_all(files.join("tree/sub")).unwrap();
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(files.join("tree/a.txt"), "a").unwrap();
        std::fs::write(files.join("tree/sub/b.txt"), "b").unwrap();
        std::fs::write(files.join("single.txt"), "s").unwrap();
        let outside = root.join("outside.txt");
        std::fs::write(&outside, "keep").unwrap();
        std::os::unix::fs::symlink(&outside, files.join("tree/link")).unwrap();
        let pairs: Vec<(PathBuf, PathBuf)> = ["tree", "single.txt", "missing"]
            .iter()
            .map(|name| {
                let info_file = info.join(format!("{name}.trashinfo"));
                std::fs::write(&info_file, "[Trash Info]\n").unwrap();
                (files.join(name), info_file)
            })
            .collect();

        let mut seen = Vec::new();
        remove_trees_counted(&pairs, |p| seen.push(p)).unwrap();

        // tree, sub, a.txt, b.txt, link, single.txt; the missing item counts nothing.
        let total = 6;
        let expected: Vec<_> = (1..=total)
            .map(|done| EmptyTrashProgress { done, total })
            .collect();
        assert_eq!(seen, expected);
        assert_eq!(std::fs::read_dir(&files).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(&info).unwrap().count(), 0);
        assert!(
            outside.exists(),
            "a symlink target outside the Trash survives"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
