//! Destination files an overwrite replaced: trashed first, restored by undo/redo.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use file_manager_platform::{
    TrashEntry, list_trash_items, move_to_trash_recorded, restore_trash_items,
};

use super::UndoAction;

/// A file moved to the Trash during an overwrite, undo or redo.
/// `since_secs` is the start of the operation, not an identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacedItem {
    pub path: PathBuf,
    pub since_secs: i64,
    pub trash_id: OsString,
}

/// A previous Trash entry for the same path may have the same or a later
/// deletion time. Only ids added by this operation can identify its files.
fn trash_for_history(paths: &[PathBuf]) -> Result<Vec<ReplacedItem>, String> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let before = list_trash_items()?
        .into_iter()
        .map(|item| item.id)
        .collect();
    let since_secs = now_secs();
    let mut moved = Vec::new();
    let result = paths.iter().try_for_each(|path| {
        let (recorded, result) = move_to_trash_recorded(std::slice::from_ref(path));
        moved.extend(recorded);
        result
    });
    if moved.is_empty() {
        return result.map(|()| Vec::new());
    }
    let mut errors: Vec<_> = result.err().into_iter().collect();
    let items = record_new_entries(moved, &before, since_secs, &mut errors);
    if !errors.is_empty() {
        return Err(restore_after_failure(&items, errors.join("; ")));
    }
    Ok(items)
}

fn record_new_entries(
    moved: Vec<PathBuf>,
    before: &HashSet<OsString>,
    since_secs: i64,
    errors: &mut Vec<String>,
) -> Vec<ReplacedItem> {
    let mut added = HashMap::new();
    let listed = match list_trash_items() {
        Ok(items) => items,
        Err(err) => {
            errors.push(err);
            Vec::new()
        }
    };
    for item in listed {
        if !before.contains(&item.id) {
            // Two new entries for one path are ambiguous. Never guess which to restore.
            added
                .entry(item.original_path)
                .and_modify(|id| *id = None)
                .or_insert(Some(item.id));
        }
    }
    let mut items = Vec::with_capacity(moved.len());
    for path in moved {
        match added.remove(&path).flatten() {
            Some(trash_id) => items.push(ReplacedItem {
                path,
                since_secs,
                trash_id,
            }),
            None => errors.push(format!(
                "Cannot identify the Trash entry for \"{}\".",
                path.display()
            )),
        }
    }
    items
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
    let mut items = trash_for_history(&[dst.to_owned()])
        .map_err(|err| format!("Cannot replace \"{}\": {err}", dst.display()))?;
    let item = items
        .pop()
        .ok_or_else(|| format!("The Trash did not record \"{}\".", dst.display()))?;
    let recorded = item.path.clone();
    replaced.push(item);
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
    let copies = trash_for_history(&existing)?;
    restore_replaced(replaced).map_err(|err| restore_after_failure(&copies, err))?;
    let created_trash_ids = copies.into_iter().map(|item| item.trash_id).collect();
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
    let replaced = redo_with_replacements(replaced, || {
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

/// Redo only after recording all the destinations it will replace.
pub(super) fn redo_with_replacements(
    replaced: &[ReplacedItem],
    redo: impl FnOnce() -> Result<(), String>,
) -> Result<Vec<ReplacedItem>, String> {
    let paths: Vec<_> = replaced.iter().map(|item| item.path.clone()).collect();
    let trashed = trash_for_history(&paths)?;
    redo().map_err(|err| restore_after_failure(&trashed, err))?;
    Ok(trashed)
}

fn restore_after_failure(trashed: &[ReplacedItem], err: String) -> String {
    match restore_replaced(trashed) {
        Ok(()) => err,
        Err(restore) => format!("{err}\nCould not restore all destinations: {restore}"),
    }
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
