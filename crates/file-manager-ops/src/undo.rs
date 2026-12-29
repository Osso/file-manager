use std::path::{Path, PathBuf};

use file_manager_core::{count_noun, rename_no_replace};
use file_manager_platform::{move_to_trash, move_to_trash_recorded};
use uuid::Uuid;

use crate::source_stamp::SourceStamp;

mod replaced;

use replaced::{redo_overwritten_copy, restore_replaced, undo_overwritten_copy};

pub use file_manager_platform::DeletedItem;
pub(crate) use replaced::trash_replaced;

/// One file, link, or whole new folder made by a Copy. The device and inode
/// survive in-place edits and Trash round trips. Creation time, when available,
/// also distinguishes a new file that reused the old inode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedItem {
    pub path: PathBuf,
    device: u64,
    inode: u64,
    created: Option<std::time::SystemTime>,
}

impl CopiedItem {
    pub fn record(path: &Path) -> Result<Self, String> {
        let meta = path
            .symlink_metadata()
            .map_err(|err| format!("Cannot identify the copy at \"{}\": {err}", path.display()))?;
        Ok(Self::from_metadata(path, &meta))
    }

    pub(crate) fn from_metadata(path: &Path, meta: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            path: path.to_owned(),
            device: meta.dev(),
            inode: meta.ino(),
            created: meta.created().ok(),
        }
    }

    pub(crate) fn same_file(&self, other: &Self) -> bool {
        self.device == other.device && self.inode == other.inode && self.created == other.created
    }

    /// Missing copies need no removal. A different item or a failed lookup
    /// blocks the whole undo before any copies go to the Trash.
    pub(crate) fn check_present(&self) -> Result<bool, String> {
        let path = &self.path;
        match path.symlink_metadata() {
            Ok(meta) if Self::from_metadata(path, &meta) == *self => Ok(true),
            Ok(_) => Err(format!(
                "Cannot undo copy: another item is at \"{}\".",
                path.display()
            )),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(format!(
                "Cannot undo copy: cannot check \"{}\": {err}",
                path.display()
            )),
        }
    }
}

/// Reversible filesystem transaction recorded for `Ctrl+Z` / `Ctrl+Y`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoAction {
    Rename {
        from: PathBuf,
        to: PathBuf,
    },
    BulkRename {
        pairs: Vec<(PathBuf, PathBuf)>,
    },
    Move {
        pairs: Vec<(PathBuf, PathBuf)>,
        /// Destination files the move overwrote, in the Trash; undo restores them.
        replaced: Vec<DeletedItem>,
        /// Source folders removed once their items were merged into an existing folder, inner
        /// ones first, with that folder. Undo makes them again and leaves the other in place.
        merged_folders: Vec<(PathBuf, PathBuf)>,
    },
    GroupIntoFolder {
        folder: PathBuf,
        pairs: Vec<(PathBuf, PathBuf)>,
    },
    Copy {
        created: Vec<CopiedItem>,
        /// Destination files the copy overwrote, in the Trash; undo restores them.
        replaced: Vec<DeletedItem>,
        /// Copies moved to the Trash by undo. Only a redo entry has these.
        trashed_copies: Vec<DeletedItem>,
    },
    /// Symlinks or hardlinks made by Create … Here or Paste as Link.
    CreateLinks {
        created: Vec<PathBuf>,
    },
    CreateDir {
        path: PathBuf,
    },
    CreateFile {
        path: PathBuf,
    },
    /// Only the Trash entries created by this Delete, including a partial success.
    Trash {
        items: Vec<DeletedItem>,
    },
}

/// Moves `paths` to the Trash. Returns the undo action for the items that moved (`None` when
/// none did) and the error for those that did not.
pub fn trash_with_undo(paths: &[PathBuf]) -> (Option<UndoAction>, Result<(), String>) {
    let before = match replaced::list_trash_ids() {
        Ok(ids) => ids,
        Err(err) => return (None, Err(err)),
    };
    let (moved, result) = move_to_trash_recorded(paths);
    if moved.is_empty() {
        return (None, result);
    }
    let mut errors: Vec<_> = result.err().into_iter().collect();
    let items = replaced::record_new_entries(moved, &before, &mut errors);
    let undo = (!items.is_empty()).then_some(UndoAction::Trash { items });
    let result = if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    };
    (undo, result)
}

impl UndoAction {
    pub fn label(&self) -> String {
        match self {
            Self::Rename { to, .. } => format!("Rename \"{}\"", file_name_of(to)),
            Self::BulkRename { pairs } => {
                format!("Bulk Rename {}", count_noun(pairs.len(), "item"))
            }
            Self::Move {
                pairs,
                merged_folders,
                ..
            } if pairs.is_empty() && !merged_folders.is_empty() => {
                format!("Move {}", count_noun(merged_folders.len(), "folder"))
            }
            Self::Move { pairs, .. } => format!("Move {}", count_noun(pairs.len(), "item")),
            Self::GroupIntoFolder { folder, pairs } => {
                format!(
                    "Group {} into \"{}\"",
                    count_noun(pairs.len(), "item"),
                    file_name_of(folder)
                )
            }
            Self::Copy { created, .. } => format!("Copy {}", count_noun(created.len(), "item")),
            Self::CreateLinks { created } => {
                format!("Create {}", count_noun(created.len(), "link"))
            }
            Self::CreateDir { path } => format!("Create folder \"{}\"", file_name_of(path)),
            Self::CreateFile { path } => format!("Create file \"{}\"", file_name_of(path)),
            Self::Trash { items } => match items.as_slice() {
                [one] => format!("Move \"{}\" to Trash", file_name_of(&one.path)),
                many => format!("Move {} to Trash", count_noun(many.len(), "item")),
            },
        }
    }

    fn execute_undo(&self, on_restored: impl FnMut(&Path)) -> Result<Option<Self>, String> {
        match self {
            Self::Rename { from, to } => rename_checked(to, from, "undo")?,
            Self::BulkRename { pairs } => {
                let reversed: Vec<(PathBuf, PathBuf)> = pairs
                    .iter()
                    .map(|(from, to)| (to.clone(), from.clone()))
                    .collect();
                rename_pairs_two_phase(&reversed)?;
            }
            Self::Move {
                pairs,
                replaced,
                merged_folders,
            } => undo_move_with_replaced(pairs, replaced, merged_folders)?,
            Self::GroupIntoFolder { folder, pairs } => {
                move_pairs_back(pairs, "undo grouping")?;
                remove_if_empty(folder, "undo grouping");
            }
            Self::Copy {
                created, replaced, ..
            } => return undo_overwritten_copy(created, replaced),
            Self::CreateLinks { created } => {
                trash_existing_copies(created)?;
                // Undo moves links to Trash and is not directly redoable.
                return Ok(None);
            }
            Self::CreateDir { path } => undo_create_dir(path)?,
            Self::CreateFile { path } => undo_create_file(path)?,
            Self::Trash { items } => {
                file_manager_platform::trash_bin::restore_deleted_items_reported(
                    items,
                    on_restored,
                )?;
            }
        }
        Ok(Some(self.clone()))
    }

    /// Redoes the action. Returns the undo entry for what was redone, kept even when the redo
    /// failed part way (a Trash redo that moved some of its items).
    fn execute_redo(&self) -> (Option<Self>, Result<(), String>) {
        let result = match self {
            Self::Rename { from, to } => rename_checked(from, to, "redo"),
            Self::BulkRename { pairs } => rename_pairs_two_phase(pairs),
            Self::Move {
                pairs,
                replaced,
                merged_folders,
            } => {
                return entry_or_error(redo_move_with_replaced(pairs, replaced, merged_folders));
            }
            // `relocate` recreates the folder as the first item's parent, after the checks.
            Self::GroupIntoFolder { pairs, .. } => relocate_all(
                pairs.iter().map(|(o, d)| (o.as_path(), d.as_path())),
                "redo grouping",
            ),
            // A new folder: something there since (a link to a folder too) is an error.
            Self::CreateDir { path } => std::fs::create_dir(path)
                .map_err(|e| format!("Failed to redo folder creation: {e}")),
            Self::CreateFile { path } => redo_create_file(path),
            Self::Copy {
                created,
                replaced,
                trashed_copies,
            } => {
                return entry_or_error(redo_overwritten_copy(created, replaced, trashed_copies));
            }
            Self::CreateLinks { .. } => {
                Err("Redoing an undone link creation is not supported.".to_string())
            }
            Self::Trash { items } => return redo_trash(items),
        };
        (result.is_ok().then(|| self.clone()), result)
    }
}

/// The undo entry and result of a redo that either finishes or changes nothing.
fn entry_or_error(redone: Result<UndoAction, String>) -> (Option<UndoAction>, Result<(), String>) {
    match redone {
        Ok(entry) => (Some(entry), Ok(())),
        Err(err) => (None, Err(err)),
    }
}

/// Moves the copies in `created` that still exist to the Trash. A copied link counts even
/// when it points nowhere.
fn trash_existing_copies(created: &[PathBuf]) -> Result<(), String> {
    let existing: Vec<PathBuf> = created
        .iter()
        .filter(|p| p.symlink_metadata().is_ok())
        .cloned()
        .collect();
    if !existing.is_empty() {
        move_to_trash(&existing)?;
    }
    Ok(())
}

fn undo_create_file(path: &PathBuf) -> Result<(), String> {
    check_still_created(path, std::fs::FileType::is_file, "file")?;
    move_to_trash(std::slice::from_ref(path))
}

/// Makes the empty file again; something there since is an error.
fn redo_create_file(path: &Path) -> Result<(), String> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map(drop)
        .map_err(|e| format!("Failed to redo file creation: {e}"))
}

/// Renames `src` back or again to `dst` for `verb` ("undo"/"redo"): `src` must still exist and
/// `dst` must still be free, or be `src` itself (a case-only rename on vfat / exfat).
fn rename_checked(src: &Path, dst: &Path, verb: &str) -> Result<(), String> {
    file_manager_core::rename_entry(src, dst).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!(
                "Cannot {verb} rename: \"{}\" no longer exists.",
                src.display()
            )
        } else if e.kind() == std::io::ErrorKind::AlreadyExists {
            format!(
                "Cannot {verb} rename: \"{}\" already exists.",
                dst.display()
            )
        } else {
            format!("Failed to {verb} rename: {e}")
        }
    })
}

/// Removes a folder whose items `what` moved away, only if it is now empty (never delete newly
/// added user files). The items are in place, so a folder that cannot go is only logged.
fn remove_if_empty(folder: &Path, what: &str) {
    if folder.is_dir()
        && let Err(err) = std::fs::remove_dir(folder)
        && err.kind() != std::io::ErrorKind::DirectoryNotEmpty
    {
        eprintln!(
            "file-manager: {what}: cannot remove {}: {err}",
            folder.display()
        );
    }
}

/// Removes a created folder; one the user has put files in since goes to Trash, not away for
/// good.
fn undo_create_dir(path: &PathBuf) -> Result<(), String> {
    check_still_created(path, std::fs::FileType::is_dir, "folder")?;
    match std::fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => {
            move_to_trash(std::slice::from_ref(path))
        }
        Err(e) => Err(format!("Failed to undo folder creation: {e}")),
    }
}

fn undo_move_with_replaced(
    pairs: &[(PathBuf, PathBuf)],
    replaced: &[DeletedItem],
    merged_folders: &[(PathBuf, PathBuf)],
) -> Result<(), String> {
    replaced::check_trash_entries(replaced)?;
    for (folder, _) in merged_folders {
        std::fs::create_dir_all(folder).map_err(|e| {
            format!(
                "Cannot undo move: creating \"{}\" failed: {e}",
                folder.display()
            )
        })?;
    }
    move_pairs_back(pairs, "undo move")?;
    restore_replaced(replaced)
}

/// Redoes a move that overwrote files: trashes the restored replaced files, then moves
/// the items back to their destinations. An item gone or a destination taken by another
/// file stops it before anything moves; a destination the restore filled is free again
/// once its file is in the Trash.
fn redo_move_with_replaced(
    pairs: &[(PathBuf, PathBuf)],
    replaced: &[DeletedItem],
    merged_folders: &[(PathBuf, PathBuf)],
) -> Result<UndoAction, String> {
    let sources = pairs.iter().map(|(from, _)| from);
    let merge_targets = merged_folders.iter().map(|(_, to)| to);
    if let Some(gone) = sources
        .chain(merge_targets)
        .find(|path| path.symlink_metadata().is_err())
    {
        return Err(format!(
            "Cannot redo move: \"{}\" no longer exists.",
            gone.display()
        ));
    }
    replaced::check_redo_destinations(pairs.iter().map(|(_, to)| to.as_path()), replaced)?;
    let replaced = replaced::redo_with_replacements(replaced, || {
        relocate_all(
            pairs.iter().map(|(o, d)| (o.as_path(), d.as_path())),
            "redo move",
        )
    })?;
    for (folder, _) in merged_folders {
        remove_if_empty(folder, "redo move");
    }
    Ok(UndoAction::Move {
        pairs: pairs.to_vec(),
        replaced,
        merged_folders: merged_folders.to_vec(),
    })
}

/// Moves `items` to the Trash again. An item gone since the undo stops it before anything
/// moves, like the other redos; an item that then fails to move leaves the others trashed,
/// with their undo entry.
fn redo_trash(items: &[DeletedItem]) -> (Option<UndoAction>, Result<(), String>) {
    let paths: Vec<_> = items.iter().map(|item| item.path.clone()).collect();
    if let Some(gone) = paths.iter().find(|p| p.symlink_metadata().is_err()) {
        let err = format!("Cannot redo: \"{}\" no longer exists.", gone.display());
        return (None, Err(err));
    }
    trash_with_undo(&paths)
}

/// Undo of a creation acts only on what was created: `path` must still be a `kind` (a link is
/// not followed), else the user has replaced or removed it and undo refuses.
fn check_still_created(
    path: &Path,
    is_kind: fn(&std::fs::FileType) -> bool,
    kind: &str,
) -> Result<(), String> {
    match path.symlink_metadata() {
        Ok(meta) if is_kind(&meta.file_type()) => Ok(()),
        Ok(_) => Err(format!(
            "Cannot undo: \"{}\" is no longer the {kind} that was created.",
            path.display()
        )),
        Err(_) => Err(format!(
            "Cannot undo: \"{}\" no longer exists.",
            path.display()
        )),
    }
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Moves every `(original, moved)` pair back to its original path, last first.
fn move_pairs_back(pairs: &[(PathBuf, PathBuf)], what: &str) -> Result<(), String> {
    let back = pairs.iter().rev().map(|(o, d)| (d.as_path(), o.as_path()));
    relocate_all(back, what)
}

/// Moves each `(src, dst)`; first checks that every source is there and every target free, so
/// a missing or taken item moves nothing instead of leaving part of the batch moved.
fn relocate_all<'a>(
    pairs: impl Iterator<Item = (&'a Path, &'a Path)> + Clone,
    what: &str,
) -> Result<(), String> {
    for (src, dst) in pairs.clone() {
        if std::fs::symlink_metadata(src).is_err() {
            return Err(format!(
                "Cannot {what}: \"{}\" no longer exists.",
                src.display()
            ));
        }
        if std::fs::symlink_metadata(dst).is_ok() {
            return Err(format!(
                "Cannot {what}: \"{}\" already exists.",
                dst.display()
            ));
        }
    }
    // A failure part way puts back the items already moved, so the action can be tried again.
    let mut done: Vec<(&Path, &Path)> = Vec::new();
    for (src, dst) in pairs {
        if let Err(err) = relocate(src, dst, what) {
            let stuck: Vec<String> = done
                .iter()
                .rev()
                .filter(|(moved_from, moved_to)| relocate(moved_to, moved_from, what).is_err())
                .map(|(moved_from, _)| format!("\"{}\"", moved_from.display()))
                .collect();
            return Err(if stuck.is_empty() {
                err
            } else {
                format!("{err}; could not put back {}", stuck.join(", "))
            });
        }
        done.push((src, dst));
    }
    Ok(())
}

/// Moves `src` to `dst` (rename, or copy and delete across filesystems).
fn relocate(src: &Path, dst: &Path, what: &str) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "Cannot {what}: creating \"{}\" failed: {e}",
                parent.display()
            )
        })?;
    }
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            move_across_devices(src, dst, what)
        }
        Err(e) => Err(format!("Cannot {what} of \"{}\": {e}", src.display())),
    }
}

/// Across drives: copies `src` to `dst`, then removes the original only once the copy is
/// whole and nothing in `src` changed since; else the copy is removed again.
fn move_across_devices(src: &Path, dst: &Path, what: &str) -> Result<(), String> {
    let mut stamps = Vec::new();
    let copied = copy_tree(src, dst, &mut stamps)
        .and_then(|()| stamps.iter().try_for_each(SourceStamp::check_unchanged));
    if let Err(err) = copied {
        if let Err(cleanup) = remove_tree(dst) {
            return Err(format!(
                "Cannot {what}: {err}; the partial copy \"{}\" could not be removed: {cleanup}",
                dst.display()
            ));
        }
        return Err(format!("Cannot {what}: {err}"));
    }
    remove_tree(src).map_err(|e| {
        format!(
            "Cannot {what}: copied, but removing \"{}\" failed: {e}",
            src.display()
        )
    })
}

/// Renames every `(src, dst)` pair through unique temporary siblings, so swapped or chained
/// names (`a -> b`, `b -> a`) never collide. Nothing is renamed when a source is gone or a
/// target is taken by an item outside the batch. On failure the renames already made are
/// undone; an item that cannot be put back is named in the error.
pub fn rename_pairs_two_phase(pairs: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    check_rename_pairs(pairs)?;
    let mut staged: Vec<PathBuf> = Vec::with_capacity(pairs.len());
    for (src, _) in pairs {
        let parent = src.parent().unwrap_or_else(|| Path::new(""));
        let tmp = parent.join(format!(".file_manager_ren_{}", Uuid::new_v4().simple()));
        if let Err(err) = rename_no_replace(src, &tmp) {
            let error = format!("Failed to stage \"{}\": {err}", src.display());
            return Err(rollback_renames(error, pairs, &staged, 0));
        }
        staged.push(tmp);
    }
    for (i, (tmp, (_, dst))) in staged.iter().zip(pairs).enumerate() {
        if let Err(err) = rename_no_replace(tmp, dst) {
            let error = format!("Failed to rename to \"{}\": {err}", dst.display());
            return Err(rollback_renames(error, pairs, &staged, i));
        }
    }
    Ok(())
}

/// Every source exists, no two pairs share a target, and every target is free, renamed away in
/// the same batch, or the source itself (a case-only rename on vfat / exfat).
fn check_rename_pairs(pairs: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    use std::collections::HashSet;
    let sources: HashSet<&Path> = pairs.iter().map(|(src, _)| src.as_path()).collect();
    let mut targets = HashSet::new();
    for (src, dst) in pairs {
        if src.symlink_metadata().is_err() {
            return Err(format!("\"{}\" no longer exists.", src.display()));
        }
        if !targets.insert(dst.as_path()) {
            return Err(format!(
                "More than one item would be named \"{}\".",
                dst.display()
            ));
        }
        if dst.symlink_metadata().is_ok()
            && !sources.contains(dst.as_path())
            && !file_manager_core::is_case_alias(src, dst)
        {
            return Err(format!("\"{}\" already exists.", dst.display()));
        }
    }
    Ok(())
}

/// Vacate every completed destination before restoring any source: in a swap, each
/// destination is another file's original name. Never restore from a slot we failed to claim.
fn rollback_renames(
    error: String,
    pairs: &[(PathBuf, PathBuf)],
    staged: &[PathBuf],
    placed: usize,
) -> String {
    let mut restore = Vec::with_capacity(staged.len());
    let mut failed = Vec::new();
    for (i, ((src, dst), tmp)) in pairs.iter().zip(staged).enumerate() {
        if i < placed
            && let Err(err) = rename_no_replace(dst, tmp)
        {
            failed.push(format!(
                "\"{}\" is left at \"{}\" ({err})",
                src.display(),
                dst.display()
            ));
        } else {
            restore.push((tmp, src));
        }
    }
    for (tmp, src) in restore {
        if let Err(err) = rename_no_replace(tmp, src) {
            failed.push(format!(
                "\"{}\" is left at \"{}\" ({err})",
                src.display(),
                tmp.display()
            ));
        }
    }
    if failed.is_empty() {
        error
    } else {
        format!("{error}; could not restore {}", failed.join(", "))
    }
}

/// Copies `src` to `dst` as the transfer queue does: links as links, and a socket, FIFO or
/// device is an error (reading a FIFO would wait forever). `stamps` gets the state of each
/// source item from before it was read.
fn copy_tree(src: &Path, dst: &Path, stamps: &mut Vec<SourceStamp>) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(src)
        .map_err(|e| format!("reading \"{}\" failed: {e}", src.display()))?;
    stamps.push(SourceStamp::new(src, &meta));
    let file_type = meta.file_type();
    if file_type.is_symlink() {
        let target = std::fs::read_link(src)
            .map_err(|e| format!("reading the link \"{}\" failed: {e}", src.display()))?;
        std::os::unix::fs::symlink(target, dst)
            .map_err(|e| format!("creating the link \"{}\" failed: {e}", dst.display()))
    } else if file_type.is_dir() {
        std::fs::create_dir(dst)
            .map_err(|e| format!("creating \"{}\" failed: {e}", dst.display()))?;
        for entry in std::fs::read_dir(src)
            .map_err(|e| format!("listing \"{}\" failed: {e}", src.display()))?
        {
            let entry = entry.map_err(|e| format!("listing \"{}\" failed: {e}", src.display()))?;
            copy_tree(&entry.path(), &dst.join(entry.file_name()), stamps)?;
        }
        Ok(())
    } else if file_type.is_file() {
        std::fs::copy(src, dst)
            .map(|_| ())
            .map_err(|e| format!("copying \"{}\" failed: {e}", src.display()))
    } else {
        Err(format!(
            "\"{}\" is a pipe, socket or device and cannot be moved across drives",
            src.display()
        ))
    }
}

/// Removes `path`; a link is removed, never what it points to.
fn remove_tree(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Bounded stack storing up to 100 undoable/redoable filesystem operations.
#[derive(Debug, Default)]
pub struct UndoHistory {
    undo_stack: Vec<UndoAction>,
    redo_stack: Vec<UndoAction>,
}

impl UndoHistory {
    const MAX_ENTRIES: usize = 100;

    pub fn push(&mut self, action: UndoAction) {
        self.undo_stack.push(action);
        if self.undo_stack.len() > Self::MAX_ENTRIES {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// The action the next `undo` would run, without removing it.
    pub fn peek_undo(&self) -> Option<&UndoAction> {
        self.undo_stack.last()
    }

    pub fn undo(&mut self) -> Result<String, String> {
        self.undo_with_restored(|_| {})
    }

    /// Like `undo`, calling `on_restored` once for each Trash item the undo actually
    /// restored, before its Trash info file is removed.
    pub fn undo_with_restored(&mut self, on_restored: impl FnMut(&Path)) -> Result<String, String> {
        let Some(action) = self.undo_stack.pop() else {
            return Err("Nothing to undo.".to_string());
        };
        let label = action.label();
        match action.execute_undo(on_restored) {
            Ok(Some(redo_action)) => {
                self.redo_stack.push(redo_action);
                Ok(format!("Undid {label}"))
            }
            Ok(None) => Ok(format!("Undid {label}")),
            // A failed entry is dropped, so the next Ctrl+Z reaches the action before it.
            Err(err) => Err(format!("{err}\nRemoved from the undo list: {label}.")),
        }
    }

    /// The new undo entry describes what actually changed, even if only some
    /// of the requested items went to the Trash. Never return an earlier entry.
    pub fn redo_with_action(&mut self) -> (Option<&UndoAction>, Result<String, String>) {
        let next = self.undo_stack.len();
        let result = self.redo();
        (self.undo_stack.get(next), result)
    }

    pub fn redo(&mut self) -> Result<String, String> {
        let Some(action) = self.redo_stack.pop() else {
            return Err("Nothing to redo.".to_string());
        };
        let label = action.label();
        let (undo_action, result) = action.execute_redo();
        self.undo_stack.extend(undo_action);
        match result {
            Ok(()) => Ok(format!("Redid {label}")),
            Err(err) => Err(format!("{err}\nRemoved from the redo list: {label}.")),
        }
    }
}

#[cfg(test)]
mod tests;
