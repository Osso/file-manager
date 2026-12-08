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
        let items = trash::os_limited::list()
            .map_err(|e| format!("Failed listing Trash items: {e}"))?;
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

/// Permanently empties all items from the OS Trash / Recycle Bin.
pub fn empty_trash() -> Result<usize, String> {
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        let items = trash::os_limited::list()
            .map_err(|e| format!("Failed reading Trash: {e}"))?;
        let count = items.len();
        if count == 0 {
            return Ok(0);
        }
        trash::os_limited::purge_all(items)
            .map_err(|e| format!("Failed emptying Trash: {e}"))?;
        Ok(count)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err("Emptying Trash is not supported on this platform.".to_string())
    }
}
