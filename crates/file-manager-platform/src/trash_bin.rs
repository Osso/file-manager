//! Freedesktop Trash inspection, item restoration, and permanent purging via `trash::os_limited`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use file_manager_core::count_noun;

use crate::mount_guard::MountGuard;

/// Lightweight display entry representing one item currently in the Trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashEntry {
    /// Platform-specific opaque identifier used to target exact items for restore/purge, kept
    /// byte for byte: two names that differ only in bytes that are not UTF-8 stay apart.
    pub id: OsString,
    pub name: String,
    pub original_parent: PathBuf,
    pub original_path: PathBuf,
    /// Deletion timestamp (Unix seconds).
    pub deleted_secs: i64,
    /// Which info file `id` named when it was listed: another item can get the same `id` later.
    pub fingerprint: InfoFingerprint,
}

/// Identity of the `.trashinfo` file an item was recorded from: its inode and ctime
/// as shown by `symlink_metadata`. A purged info file's name can be reused by a later
/// delete of the same path, usually with a different inode or ctime.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct InfoFingerprint {
    inode: u64,
    ctime_secs: i64,
    ctime_nanos: u32,
}

fn info_fingerprint(info: &Path) -> Result<InfoFingerprint, String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(info).map_err(|err| fs_error(info, err))?;
    Ok(InfoFingerprint {
        inode: meta.ino(),
        ctime_secs: meta.ctime(),
        ctime_nanos: meta.ctime_nsec() as u32,
    })
}

impl TrashEntry {
    /// Restore moves the data and removes its info file. Check both folders
    /// before undo or redo moves anything out of the way. Do not follow links.
    pub fn check_data(&self) -> Result<(), String> {
        let info = Path::new(&self.id);
        let data = trash_data_path(info)?;
        let check = std::fs::symlink_metadata(&data)
            .and_then(|_| crate::launch::check_parent_access(&data))
            .and_then(|()| crate::launch::check_parent_access(info));
        check.map_err(|err| {
            format!(
                "Cannot restore \"{}\" from the Trash: {err}",
                self.original_path.display()
            )
        })
    }
}

/// `$XDG_DATA_HOME/Trash/info`: one `.trashinfo` file per item in the home Trash, so it changes
/// whenever an item is trashed, restored or deleted.
pub fn home_trash_info_dir() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("Trash").join("info"))
}

/// One item a Delete (or an overwrite) moved to the Trash, named by its original path and
/// the Trash info file recorded for it, so it can be restored by that exact entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedItem {
    pub path: PathBuf,
    pub trash_id: OsString,
    fingerprint: InfoFingerprint,
}

impl DeletedItem {
    /// Records the Trash item just made for `path` at info file `trash_id`, taking a
    /// fingerprint of the info file (not following links) so a later item that reuses
    /// the same info name is not mistaken for this one.
    pub fn record(path: PathBuf, trash_id: OsString) -> Result<Self, String> {
        let fingerprint = info_fingerprint(Path::new(&trash_id))?;
        Ok(Self {
            path,
            trash_id,
            fingerprint,
        })
    }

    /// Whether the info file still is the one recorded by [`record`](Self::record):
    /// same inode and ctime, links not followed. A missing or replaced info file,
    /// even one with the same path and id for another original path, is not current.
    pub fn is_current(&self) -> bool {
        info_fingerprint(Path::new(&self.trash_id)).is_ok_and(|now| now == self.fingerprint)
    }
}

/// Fails naming the home Trash `info/` folder when it cannot be listed or searched, so an
/// unreadable folder is never reported as an empty Trash. A missing folder (no home Trash)
/// is fine. Opening `info/.` needs read and search permission on the folder, not write.
fn check_home_trash_info_readable() -> Result<(), String> {
    let Some(info) = home_trash_info_dir() else {
        return Ok(());
    };
    match std::fs::read_dir(info.join(".")) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!(
            "Cannot list or search Trash folder {}: {e}",
            info.display()
        )),
    }
}

/// Lists all items currently in the Trash, newest first. An unreadable home Trash `info/`
/// folder is an error naming that folder, never an empty list.
pub fn list_trash_items() -> Result<Vec<TrashEntry>, String> {
    check_home_trash_info_readable()?;
    let items =
        trash::os_limited::list().map_err(|e| format!("Failed listing Trash items: {e}"))?;
    let mut out: Vec<TrashEntry> = items
        .into_iter()
        .filter_map(|item| {
            // No info file any more: restored or deleted since the listing.
            let fingerprint = info_fingerprint(Path::new(&item.id)).ok()?;
            let original_path = item.original_path();
            Some(TrashEntry {
                fingerprint,
                id: item.id.clone(),
                name: item.name.to_string_lossy().into_owned(),
                original_parent: item.original_parent,
                original_path,
                deleted_secs: item.time_deleted,
            })
        })
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.deleted_secs));
    Ok(out)
}

/// Restores the listed Trash `entries` to their original locations.
pub fn restore_trash_items(entries: &[TrashEntry]) -> Result<usize, String> {
    restore_each(listed_trash_items(entries, "restore")?)
}

/// Restores `items` one at a time, newest first, so one item that cannot go back (its original
/// path is taken, e.g. by an older copy of the same file restored just before) does not stop
/// the others. Returns how many were restored, or an error naming every item left in the Trash.
fn restore_each(items: Vec<trash::TrashItem>) -> Result<usize, String> {
    restore_each_reported(items, |_| {})
}

/// Like `restore_each`, calling `on_restored` with an item's original path once its Trash
/// payload has been renamed back, before its info file is removed.
fn restore_each_reported(
    mut items: Vec<trash::TrashItem>,
    mut on_restored: impl FnMut(&Path),
) -> Result<usize, String> {
    items.sort_by_key(|item| std::cmp::Reverse(item.time_deleted));
    let total = items.len();
    let mut failures = Vec::new();
    for item in items {
        if let Err(err) = restore_item(&item, &mut on_restored) {
            failures.push(format!(
                "\"{}\" to \"{}\" ({err})",
                item.name.to_string_lossy(),
                item.original_parent.display()
            ));
        }
    }
    if failures.is_empty() {
        return Ok(total);
    }
    Err(format!(
        "Restored {} of {}. Not restored: {}",
        total - failures.len(),
        count_noun(total, "item"),
        failures.join("; ")
    ))
}

/// The payload path for a Trash info file: the same-named entry under the sibling `files/`.
fn trash_data_path(info: &Path) -> Result<PathBuf, String> {
    let trash_dir = info
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| format!("Not a Trash info file: {}", info.display()))?;
    Ok(trash_dir
        .join("files")
        .join(info.file_stem().unwrap_or_default()))
}

/// Moves one Trash item back to its original path, then removes its info file, calling
/// `on_restored` with the original path between the two. An empty placeholder claims the
/// path first, so whatever is already there is never replaced; a failed move removes it again.
fn restore_item(item: &trash::TrashItem, on_restored: &mut dyn FnMut(&Path)) -> Result<(), String> {
    let info = Path::new(&item.id);
    let data = trash_data_path(info)?;
    // Before the move: with the data back and the info file left, the restore would look failed.
    crate::launch::check_parent_access(info).map_err(|e| fs_error(info, e))?;
    let target = item.original_path();
    let is_dir = std::fs::symlink_metadata(&data)
        .map_err(|e| fs_error(&data, e))?
        .is_dir();
    std::fs::create_dir_all(&item.original_parent)
        .map_err(|e| fs_error(&item.original_parent, e))?;
    claim_path(&target, is_dir)?;
    if let Err(e) = std::fs::rename(&data, &target) {
        let released = if is_dir {
            std::fs::remove_dir(&target)
        } else {
            std::fs::remove_file(&target)
        };
        let left = released
            .err()
            .map(|r| format!("; the empty placeholder {} is left: {r}", target.display()))
            .unwrap_or_default();
        return Err(format!("{}{left}", fs_error(&data, e)));
    }
    on_restored(&target);
    std::fs::remove_file(info).map_err(|e| fs_error(info, e))
}

/// Creates an empty folder (`is_dir`) or file at `path`, failing when anything is there.
/// A link in the Trash is restored as a file: `is_dir` comes from the link itself.
fn claim_path(path: &Path, is_dir: bool) -> Result<(), String> {
    let created = if is_dir {
        std::fs::create_dir(path)
    } else {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map(drop)
    };
    match created {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(format!("\"{}\" already exists", path.display()))
        }
        other => other.map_err(|e| fs_error(path, e)),
    }
}

fn fs_error(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// A readable reason for `err`; the crate's own message is its `Debug` form, which for a
/// collision lists every remaining Trash item.
pub(crate) fn describe_trash_error(err: &trash::Error) -> String {
    match err {
        trash::Error::RestoreCollision { path, .. } => {
            format!("\"{}\" already exists", path.display())
        }
        trash::Error::FileSystem { path, source } => format!("{}: {source}", path.display()),
        other => other.to_string(),
    }
}

/// The Trash items `entries` were listed from; `verb` names the action in the errors. One no
/// longer in the Trash (restored or deleted since, maybe by another program, even when a later
/// item has its `id`) is an error, so the action is not reported as done.
fn listed_trash_items(entries: &[TrashEntry], verb: &str) -> Result<Vec<trash::TrashItem>, String> {
    let current: std::collections::HashSet<&OsString> = entries
        .iter()
        .filter(|entry| info_fingerprint(Path::new(&entry.id)) == Ok(entry.fingerprint))
        .map(|entry| &entry.id)
        .collect();
    let items =
        trash::os_limited::list().map_err(|e| format!("Failed reading Trash for {verb}: {e}"))?;
    let found: Vec<trash::TrashItem> = items
        .into_iter()
        .filter(|item| current.contains(&item.id))
        .collect();
    if found.len() < entries.len() {
        return Err(format!(
            "Cannot {verb}: {} of {} no longer in the Trash.",
            entries.len() - found.len(),
            count_noun(entries.len(), "item")
        ));
    }
    Ok(found)
}

/// Restores the recorded Trash entries `items`: each matches only the Trash item whose
/// id is `trash_id` and whose original path is `path`, fingerprinted when the item was
/// recorded, so an older item trashed from the same place stays and an info name reused
/// by a later delete of the same path is not restored by mistake. An entry no longer
/// current (restored, purged, or replaced since) is named in the error; the others are
/// still restored, as in `restore_each`.
pub fn restore_deleted_items(items: &[DeletedItem]) -> Result<usize, String> {
    restore_deleted_items_reported(items, |_| {})
}

/// Like `restore_deleted_items`, calling `on_restored` once for each item whose Trash
/// payload was actually renamed back, before its info file is removed.
pub fn restore_deleted_items_reported(
    items: &[DeletedItem],
    on_restored: impl FnMut(&Path),
) -> Result<usize, String> {
    let mut by_id: std::collections::HashMap<OsString, trash::TrashItem> =
        trash::os_limited::list()
            .map_err(|e| format!("Failed reading Trash for undo: {e}"))?
            .into_iter()
            .map(|item| (item.id.clone(), item))
            .collect();
    let mut chosen = Vec::new();
    let mut gone = Vec::new();
    for item in items {
        let current = by_id
            .remove(&item.trash_id)
            .filter(|found| found.original_path() == item.path && item.is_current());
        match current {
            Some(found) => chosen.push(found),
            None => gone.push(format!("\"{}\"", item.path.display())),
        }
    }
    let restored = restore_each_reported(chosen, on_restored);
    if gone.is_empty() {
        return restored;
    }
    let gone = format!("No longer in the Trash: {}", gone.join(", "));
    Err(match restored {
        Ok(count) => format!(
            "Restored {count} of {}. {gone}",
            count_noun(items.len(), "item")
        ),
        Err(err) => format!("{err}. {gone}"),
    })
}

/// Restores all items currently in the Trash. An unreadable home Trash `info/` folder is
/// an error naming that folder; nothing is restored on that path.
pub fn restore_all_trash_items() -> Result<usize, String> {
    check_home_trash_info_readable()?;
    restore_each(
        trash::os_limited::list().map_err(|e| format!("Failed reading Trash for restore: {e}"))?,
    )
}

/// Permanently deletes the listed Trash `entries`; none when one of them holds a
/// mount point.
pub fn purge_trash_items(entries: &[TrashEntry]) -> Result<usize, String> {
    let matched = listed_trash_items(entries, "delete")?;
    let mounts = MountGuard::read()?;
    for item in &matched {
        mounts.check(&trash_data_path(Path::new(&item.id))?)?;
    }
    let count = matched.len();
    trash::os_limited::purge_all(matched).map_err(|e| {
        let what = count_noun(count, "Trash item");
        format!("Failed purging {what}: {}", describe_trash_error(&e))
    })?;
    Ok(count)
}

/// Progress of emptying the Trash: entries (files, links and folders) deleted so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmptyTrashProgress {
    pub done: u64,
    pub total: u64,
}

/// Permanently empties the Trash, reporting progress after every deleted entry: everything in
/// each Trash folder, also the items the Trash listing skips (an unreadable or malformed
/// `.trashinfo`, data without one), so nothing hidden stays behind.
/// Returns the number of trashed items removed.
pub fn empty_trash(on_progress: impl FnMut(EmptyTrashProgress)) -> Result<usize, String> {
    empty_trash_folders(&trash_folders()?, on_progress)
}

/// Every Trash folder: the home Trash and those on other mounts, also one that holds only
/// items the listing skips. None when there is no Trash folder at all.
fn trash_folders() -> Result<Vec<PathBuf>, String> {
    let mut dirs: Vec<PathBuf> = match trash::os_limited::trash_folders() {
        Ok(dirs) => dirs.into_iter().collect(),
        // It fails when it finds no Trash folder; a failure to read the mounts fails the
        // listing too.
        Err(_) if trash::os_limited::list().is_ok() => Vec::new(),
        Err(e) => return Err(format!("Failed reading Trash: {e}")),
    };
    dirs.sort();
    Ok(dirs)
}

/// Empties the Freedesktop Trash folders `dirs` (each with `files/` and `info/`).
fn empty_trash_folders(
    dirs: &[PathBuf],
    on_progress: impl FnMut(EmptyTrashProgress),
) -> Result<usize, String> {
    let mut pairs = Vec::new();
    for dir in dirs {
        pairs.extend(trash_dir_pairs(dir)?);
    }
    let failures = remove_trees_counted(&pairs, on_progress);
    match failures.first() {
        None => Ok(pairs.len()),
        Some(first) => Err(format!(
            "Emptied Trash except {}. First error: {first}",
            count_noun(failures.len(), "item")
        )),
    }
}

/// Every `(data, info)` pair in the Trash folder `dir`: each entry of `files/` with its info
/// file, then each other entry of `info/` on its own (data, info: the same path). A missing
/// `files/` or `info/` holds nothing.
fn trash_dir_pairs(dir: &Path) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let entries = |sub: &str| -> Result<Vec<PathBuf>, String> {
        let folder = dir.join(sub);
        let failed = |e: std::io::Error| format!("Failed reading {}: {e}", folder.display());
        match std::fs::read_dir(&folder) {
            Ok(list) => list.map(|e| e.map(|e| e.path()).map_err(failed)).collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(failed(e)),
        }
    };
    let mut pairs: Vec<(PathBuf, PathBuf)> = entries("files")?
        .into_iter()
        .map(|data| {
            let mut info = data.file_name().unwrap_or_default().to_os_string();
            info.push(".trashinfo");
            (data, dir.join("info").join(info))
        })
        .collect();
    let paired: std::collections::HashSet<PathBuf> =
        pairs.iter().map(|(_, info)| info.clone()).collect();
    for info in entries("info")? {
        if !paired.contains(&info) {
            pairs.push((info.clone(), info));
        }
    }
    Ok(pairs)
}

/// Deletes each `(data, info)` pair: the data tree depth-first, then the info file. An item
/// that fails, or holds a mount point, is left (with its info file) and the rest are still deleted; returns one error per
/// failed item. `on_progress` runs after every deleted data entry; `total` is counted up front.
fn remove_trees_counted(
    pairs: &[(PathBuf, PathBuf)],
    mut on_progress: impl FnMut(EmptyTrashProgress),
) -> Vec<String> {
    let mounts = match MountGuard::read() {
        Ok(mounts) => mounts,
        Err(err) => return vec![err],
    };
    let mut failures = Vec::new();
    let mut unguarded = Vec::new();
    // Checked before the count, which would read through the mounted drive.
    for pair in pairs {
        match mounts.check(&pair.0) {
            Ok(()) => unguarded.push(pair),
            Err(err) => failures.push(err),
        }
    }
    let total = unguarded.iter().map(|(data, _)| count_entries(data)).sum();
    let mut progress = EmptyTrashProgress { done: 0, total };
    for (data, info) in unguarded {
        let removed = remove_tree(data, &mut |_| {
            progress.done += 1;
            on_progress(progress);
        })
        .and_then(|()| match std::fs::remove_file(info) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        });
        if let Err(err) = removed {
            failures.push(format!("{}: {err}", data.display()));
        }
    }
    failures
}

/// Entries in the tree at `path` (itself included); symlinks are not followed.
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every entry of every Trash folder goes, also the ones the listing skips, and a folder
    /// that holds only such entries (a Trash on another mount with nothing listed).
    #[test]
    fn emptying_trash_folders_removes_items_the_listing_skips() {
        let root = std::env::temp_dir().join(format!("fm-trash-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, mounted) = (root.join("home-Trash"), root.join(".Trash-1000"));
        let (files, info) = (home.join("files"), home.join("info"));
        std::fs::create_dir_all(files.join("folder/sub")).unwrap();
        std::fs::create_dir_all(&info).unwrap();
        std::fs::create_dir_all(mounted.join("files")).unwrap();
        let valid = |name: &str| {
            format!("[Trash Info]\nPath=/tmp/{name}\nDeletionDate=2026-01-01T10:00:00\n")
        };
        std::fs::write(files.join("ok.txt"), "x").unwrap();
        std::fs::write(info.join("ok.txt.trashinfo"), valid("ok.txt")).unwrap();
        std::fs::write(files.join("folder/sub/f.txt"), "x").unwrap();
        std::fs::write(info.join("folder.trashinfo"), valid("folder")).unwrap();
        std::fs::write(files.join("bad-header.txt"), "x").unwrap();
        std::fs::write(info.join("bad-header.txt.trashinfo"), "not an info file").unwrap();
        std::fs::write(files.join("no-info.txt"), "x").unwrap();
        std::fs::write(info.join("no-data.txt.trashinfo"), valid("no-data.txt")).unwrap();
        std::fs::write(mounted.join("files/orphan.txt"), "x").unwrap();

        let emptied = empty_trash_folders(&[home, mounted.clone()], |_| {});
        let left = |dir: &Path| std::fs::read_dir(dir).unwrap().count();
        let left_over = (left(&files), left(&info), left(&mounted.join("files")));
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(emptied, Ok(6));
        assert_eq!(left_over, (0, 0, 0));
    }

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
        assert!(remove_trees_counted(&pairs, |p| seen.push(p)).is_empty());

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

    #[test]
    fn an_item_that_cannot_be_deleted_does_not_stop_the_rest() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("fm-trash-fail-{}", std::process::id()));
        let (files, info) = (root.join("files"), root.join("info"));
        std::fs::create_dir_all(files.join("locked")).unwrap();
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(files.join("locked/inner.txt"), "x").unwrap();
        std::fs::write(files.join("later.txt"), "y").unwrap();
        let locked = files.join("locked");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();
        let pairs: Vec<(PathBuf, PathBuf)> = ["locked", "later.txt"]
            .iter()
            .map(|name| {
                let info_file = info.join(format!("{name}.trashinfo"));
                std::fs::write(&info_file, "[Trash Info]\n").unwrap();
                (files.join(name), info_file)
            })
            .collect();

        let failures = remove_trees_counted(&pairs, |_| {});

        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].contains("files/locked: Permission denied"),
            "{failures:?}"
        );
        assert!(!files.join("later.txt").exists());
        assert!(!info.join("later.txt.trashinfo").exists());
        assert!(
            info.join("locked.trashinfo").exists(),
            "the item left behind keeps its info file"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A Trash holding `name` (made by `make`) trashed from `original_dir`: the item and its
    /// data path. The item is built by hand, so no real Trash is read.
    fn fake_trash_item(
        root: &Path,
        original_dir: &Path,
        name: &str,
        make: impl FnOnce(&Path),
    ) -> (trash::TrashItem, PathBuf) {
        let (files, info) = (root.join("Trash/files"), root.join("Trash/info"));
        std::fs::create_dir_all(&files).unwrap();
        std::fs::create_dir_all(&info).unwrap();
        let data = files.join(name);
        make(&data);
        let info_file = info.join(format!("{name}.trashinfo"));
        std::fs::write(&info_file, "[Trash Info]\n").unwrap();
        let item = trash::TrashItem {
            id: info_file.into_os_string(),
            name: name.into(),
            original_parent: original_dir.to_path_buf(),
            time_deleted: 0,
        };
        (item, data)
    }

    /// A link to a folder comes back as the link; the folder it points to is not copied in.
    #[test]
    fn a_trashed_link_to_a_folder_is_restored_as_the_link() {
        let root = std::env::temp_dir().join(format!("fm-trash-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, docs) = (root.join("home"), root.join("docs"));
        std::fs::create_dir_all(&docs).unwrap();
        let (item, _) = fake_trash_item(&root, &home, "link", |data| {
            std::os::unix::fs::symlink(&docs, data).unwrap()
        });

        let restored = restore_each(vec![item]);
        let link = std::fs::read_link(home.join("link"));
        let info_left = root.join("Trash/info/link.trashinfo").exists();
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(restored, Ok(1));
        assert_eq!(link.ok(), Some(docs));
        assert!(!info_left);
    }

    /// A move that fails leaves the original path as it was, so a retry is not refused.
    #[test]
    fn a_failed_restore_leaves_no_placeholder() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("fm-trash-stuck-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        let (item, data) = fake_trash_item(&root, &home, "f.txt", |data| {
            std::fs::write(data, "x").unwrap()
        });
        let files = data.parent().unwrap().to_path_buf();
        std::fs::set_permissions(&files, std::fs::Permissions::from_mode(0o500)).unwrap();

        let restored = restore_each(vec![item]);
        let placeholder = home.join("f.txt").exists();
        std::fs::set_permissions(&files, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::remove_dir_all(&root).unwrap();

        let err = restored.unwrap_err();
        assert!(err.contains("Permission denied"), "{err}");
        assert!(err.contains(&home.display().to_string()), "{err}");
        assert!(!placeholder, "an empty f.txt was left at the original path");
    }

    /// Preflight passes for a dangling symlink payload (the link itself is the payload) and
    /// fails, naming the original path, for an info file whose payload is gone.
    #[test]
    fn check_data_accepts_a_dangling_link_and_rejects_an_orphan_info_file() {
        let root = std::env::temp_dir().join(format!("fm-trash-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        let (item, data) = fake_trash_item(&root, &home, "link", |data| {
            std::os::unix::fs::symlink(home.join("no-such-target"), data).unwrap();
        });
        let entry = TrashEntry {
            original_path: item.original_path(),
            original_parent: item.original_parent,
            fingerprint: InfoFingerprint::default(),
            id: item.id,
            name: "link".into(),
            deleted_secs: item.time_deleted,
        };
        let link = entry.check_data();
        std::fs::remove_file(data).unwrap();
        let orphan = entry.check_data();
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(link, Ok(()));
        let err = orphan.unwrap_err();
        assert!(
            err.contains(&format!("\"{}\"", entry.original_path.display())),
            "{err}"
        );
        assert!(err.contains("No such file or directory"), "{err}");
    }
}
