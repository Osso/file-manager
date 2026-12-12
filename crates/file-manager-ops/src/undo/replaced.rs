//! Destination files an overwrite replaced: trashed first, restored by undo/redo.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use file_manager_platform::{
    TrashEntry, list_trash_items, move_to_trash_recorded, restore_trash_items,
};

use super::UndoAction;

/// One destination file an overwrite replaced, in the Trash under `trash_id` (exact:
/// two entries for one path can share a whole-second timestamp; `since_secs` only
/// feeds the newest-entry note in restore errors).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacedItem {
    pub path: PathBuf,
    pub since_secs: i64,
    pub trash_id: OsString,
}

pub(super) fn newest_trash_id(path: &Path, since_secs: i64) -> Result<OsString, String> {
    newest_trash_id_excluding(path, since_secs, &[])
}

pub(super) fn newest_trash_id_excluding(
    path: &Path,
    since_secs: i64,
    exclude: &[OsString],
) -> Result<OsString, String> {
    let items = list_trash_items().map_err(|err| format!("Cannot read the Trash: {err}"))?;
    items
        .iter()
        .filter(|item| {
            item.original_path == *path
                && item.deleted_secs >= since_secs
                && !exclude.contains(&item.id)
        })
        .max_by_key(|item| item.deleted_secs)
        .map(|item| item.id.clone())
        .ok_or_else(|| {
            format!(
                "Cannot replace \"{}\": the Trash did not record it.",
                path.display()
            )
        })
}

pub(super) fn trash_ids_recorded(
    recorded: &[PathBuf],
    since_secs: i64,
    exclude: &[OsString],
) -> Result<Vec<OsString>, String> {
    let mut ids = Vec::new();
    for path in recorded {
        match newest_trash_id_excluding(path, since_secs, exclude) {
            Ok(id) => ids.push(id),
            Err(_) if path.symlink_metadata().is_err() => {}
            Err(err) => return Err(err),
        }
    }
    Ok(ids)
}

/// Trashes a replaced file undo restored, recording its new Trash entry.
fn trash_for_redo(path: &Path, exclude: &[OsString]) -> Result<ReplacedItem, String> {
    let since_secs = now_secs();
    let (_, result) = move_to_trash_recorded(&[path.to_path_buf()]);
    if let Err(err) = result {
        return Err(format!(
            "Cannot redo: \"{}\" could not be moved to the Trash: {err}",
            path.display()
        ));
    }
    if path.symlink_metadata().is_ok() {
        return Err(format!(
            "Cannot redo: \"{}\" was not moved to the Trash.",
            path.display()
        ));
    }
    let trash_id = newest_trash_id_excluding(path, since_secs, exclude).map_err(|err| {
        format!(
            "Cannot redo: \"{}\" could not be found in the Trash: {err}",
            path.display()
        )
    })?;
    Ok(ReplacedItem {
        path: path.to_path_buf(),
        since_secs,
        trash_id,
    })
}

pub(super) fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Trashes `dst` (about to be overwritten), recording it in `replaced` for undo and
/// returning the path the Trash recorded. A failed trash replaces nothing.
pub(crate) fn trash_replaced(
    dst: &Path,
    replaced: &mut Vec<ReplacedItem>,
) -> Result<PathBuf, String> {
    let since_secs = now_secs();
    let (moved, result) = move_to_trash_recorded(&[dst.to_path_buf()]);
    result.map_err(|err| format!("Cannot replace \"{}\": {err}", dst.display()))?;
    let [recorded] = moved.as_slice() else {
        return Err(format!(
            "Cannot replace \"{}\": the Trash did not record it.",
            dst.display()
        ));
    };
    let recorded = recorded.clone();
    let trash_id = newest_trash_id(&recorded, since_secs)?;
    replaced.push(ReplacedItem {
        path: recorded.clone(),
        since_secs,
        trash_id,
    });
    Ok(recorded)
}

fn list_trash_by_id() -> Result<HashMap<OsString, TrashEntry>, String> {
    let items = list_trash_items().map_err(|err| format!("Cannot read the Trash: {err}"))?;
    Ok(items
        .into_iter()
        .map(|item| (item.id.clone(), item))
        .collect())
}

/// Check the entire batch before moving anything out of the way. A Trash info file
/// can outlive its data, or its name can be reused for a file from another folder.
pub(super) fn check_replaced_files(replaced: &[ReplacedItem]) -> Result<(), String> {
    if replaced.is_empty() {
        return Ok(());
    }
    let trash = list_trash_by_id()?;
    for old in replaced {
        let item = trash
            .get(&old.trash_id)
            .filter(|item| item.original_path == old.path)
            .ok_or_else(|| {
                format!(
                    "Cannot undo: the replaced file \"{}\" is no longer in the Trash.",
                    old.path.display()
                )
            })?;
        item.check_data()?;
    }
    Ok(())
}

/// Undoes an overwriting copy: trashes the copies, restores what they replaced, and
/// returns the redo entry with the copies' Trash ids refreshed to where undo left them.
pub(super) fn undo_overwritten_copy(
    created: &[PathBuf],
    replaced: &[ReplacedItem],
) -> Result<Option<UndoAction>, String> {
    check_replaced_files(replaced)?;
    let existing: Vec<PathBuf> = created
        .iter()
        .filter(|p| p.symlink_metadata().is_ok())
        .cloned()
        .collect();
    let since_secs = now_secs();
    let (moved, result) = move_to_trash_recorded(&existing);
    result?;
    let exclude: Vec<OsString> = replaced.iter().map(|item| item.trash_id.clone()).collect();
    let created_trash_ids = trash_ids_recorded(&moved, since_secs, &exclude)?;
    restore_replaced(replaced)?;
    Ok(Some(UndoAction::Copy {
        created: created.to_vec(),
        replaced: replaced.to_vec(),
        created_trash_ids,
    }))
}

/// Redoes an overwriting copy: trashes the files undo restored, then restores the copies
/// undo trashed. A copy gone from the Trash, or a destination taken by another file, stops
/// the redo before anything moves.
pub(super) fn redo_overwritten_copy(
    created: &[PathBuf],
    replaced: &[ReplacedItem],
    created_trash_ids: &[OsString],
) -> Result<UndoAction, String> {
    let trash = list_trash_by_id()?;
    let mut destinations = HashSet::with_capacity(created_trash_ids.len());
    for id in created_trash_ids {
        let item = trash
            .get(id)
            .ok_or("Cannot redo: a copy undo moved to the Trash is gone.")?;
        item.check_data()?;
        destinations.insert(item.original_path.as_path());
    }
    // A copy moved away before undo never went to the Trash. Do not discard
    // the original that undo restored unless its replacement can go back.
    if let Some(old) = replaced
        .iter()
        .find(|old| !destinations.contains(old.path.as_path()))
    {
        return Err(format!(
            "Cannot redo: the copy for \"{}\" is missing from the Trash.",
            old.path.display()
        ));
    }
    check_redo_destinations(destinations.into_iter(), replaced)?;
    let replaced = redo_with_replacements(replaced, created_trash_ids, || {
        restore_trash_items(created_trash_ids)
            .map(|_| ())
            .map_err(|err| restore_failed(created, &err))
    })?;
    Ok(UndoAction::Copy {
        created: created.to_vec(),
        replaced,
        created_trash_ids: Vec::new(),
    })
}

/// Refuses a redo of an overwrite before anything moves: every file undo restored for
/// `replaced` is still there, and each destination is free or holds one of those files
/// (redo trashes it first).
pub(super) fn check_redo_destinations<'a>(
    destinations: impl Iterator<Item = &'a Path>,
    replaced: &[ReplacedItem],
) -> Result<(), String> {
    if let Some(gone) = replaced
        .iter()
        .find(|item| item.path.symlink_metadata().is_err())
    {
        return Err(format!(
            "Cannot redo: \"{}\" no longer exists.",
            gone.path.display()
        ));
    }
    for dst in destinations {
        if dst.symlink_metadata().is_ok() && !replaced.iter().any(|item| item.path == dst) {
            return Err(format!(
                "Cannot redo: \"{}\" already exists.",
                dst.display()
            ));
        }
    }
    Ok(())
}

/// Put back the destinations if moving them aside or applying the redo fails.
/// A copy and its original can share both path and deletion time, so the copy's
/// Trash id must never be used to recover the original.
pub(super) fn redo_with_replacements(
    replaced: &[ReplacedItem],
    copy_ids: &[OsString],
    redo: impl FnOnce() -> Result<(), String>,
) -> Result<Vec<ReplacedItem>, String> {
    let mut trashed = Vec::with_capacity(replaced.len());
    let prepare = replaced.iter().try_for_each(|item| {
        trashed.push(trash_for_redo(&item.path, copy_ids)?);
        Ok(())
    });
    if let Err(err) = prepare.and_then(|()| redo()) {
        return match restore_replaced(&trashed) {
            Ok(()) => Err(err),
            Err(restore) => Err(format!(
                "{err}\nCould not restore all destinations: {restore}"
            )),
        };
    }
    Ok(trashed)
}

/// Restores every replaced file by its recorded id (same-second entries for one path
/// must not be confused), naming the item on failure.
pub(super) fn restore_replaced(replaced: &[ReplacedItem]) -> Result<(), String> {
    if replaced.is_empty() {
        return Ok(());
    }
    let paths: Vec<PathBuf> = replaced.iter().map(|item| item.path.clone()).collect();
    let ids: Vec<OsString> = replaced.iter().map(|item| item.trash_id.clone()).collect();
    restore_trash_items(&ids).map_err(|err| restore_failed(&paths, &err))?;
    Ok(())
}

/// The error for a failed restore: names each item still missing from its place.
pub(super) fn restore_failed(paths: &[PathBuf], err: &str) -> String {
    let missing: Vec<String> = paths
        .iter()
        .filter(|p| p.symlink_metadata().is_err())
        .map(|p| format!("\"{}\"", p.display()))
        .collect();
    if missing.is_empty() {
        err.to_string()
    } else {
        format!("{err}; {}", newest_trash_note(paths))
    }
}

/// The still-missing paths, each with its newest Trash entry's age, so the error names
/// where the file that did not come back is.
pub(super) fn newest_trash_note(paths: &[PathBuf]) -> String {
    let listed = list_trash_items().unwrap_or_default();
    let parts: Vec<String> = paths
        .iter()
        .filter(|p| p.symlink_metadata().is_err())
        .map(|p| {
            let newest = listed
                .iter()
                .filter(|item| item.original_path == **p)
                .max_by_key(|item| item.deleted_secs);
            match newest {
                Some(item) => format!(
                    "\"{}\" is still in the Trash as \"{}\" (trashed at {})",
                    p.display(),
                    item.name,
                    item.deleted_secs
                ),
                None => format!("\"{}\" is no longer in the Trash", p.display()),
            }
        })
        .collect();
    parts.join("; ")
}
