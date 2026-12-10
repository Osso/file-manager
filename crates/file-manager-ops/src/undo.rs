use std::path::{Path, PathBuf};

use file_manager_platform::{move_to_trash, move_to_trash_recorded, restore_trashed_since};
use uuid::Uuid;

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
    },
    GroupIntoFolder {
        folder: PathBuf,
        pairs: Vec<(PathBuf, PathBuf)>,
    },
    Copy {
        created: Vec<PathBuf>,
    },
    CreateDir {
        path: PathBuf,
    },
    CreateFile {
        path: PathBuf,
    },
    /// Items moved to the Trash at or after `since_secs` (Unix seconds); undo restores them.
    Trash {
        paths: Vec<PathBuf>,
        since_secs: i64,
    },
}

/// Moves `paths` to the Trash. Returns the undo action for the items that moved (`None` when
/// none did) and the error for those that did not.
pub fn trash_with_undo(paths: &[PathBuf]) -> (Option<UndoAction>, Result<(), String>) {
    // The Trash keeps whole seconds; anything trashed in this second or later is a candidate.
    let since_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (moved, result) = move_to_trash_recorded(paths);
    let undo = (!moved.is_empty()).then_some(UndoAction::Trash {
        paths: moved,
        since_secs,
    });
    (undo, result)
}

impl UndoAction {
    pub fn label(&self) -> String {
        match self {
            Self::Rename { to, .. } => format!("Rename \"{}\"", file_name_of(to)),
            Self::BulkRename { pairs } => format!("Bulk Rename {} item(s)", pairs.len()),
            Self::Move { pairs } => format!("Move {} item(s)", pairs.len()),
            Self::GroupIntoFolder { folder, pairs } => {
                format!(
                    "Group {} item(s) into \"{}\"",
                    pairs.len(),
                    file_name_of(folder)
                )
            }
            Self::Copy { created } => format!("Copy {} item(s)", created.len()),
            Self::CreateDir { path } => format!("Create folder \"{}\"", file_name_of(path)),
            Self::CreateFile { path } => format!("Create file \"{}\"", file_name_of(path)),
            Self::Trash { paths, .. } => match paths.as_slice() {
                [one] => format!("Move \"{}\" to Trash", file_name_of(one)),
                many => format!("Move {} item(s) to Trash", many.len()),
            },
        }
    }

    fn execute_undo(&self) -> Result<Option<Self>, String> {
        match self {
            Self::Rename { from, to } => {
                if to.symlink_metadata().is_err() {
                    return Err(format!(
                        "Cannot undo rename: \"{}\" no longer exists.",
                        to.display()
                    ));
                }
                if from.symlink_metadata().is_ok() {
                    return Err(format!(
                        "Cannot undo rename: \"{}\" already exists.",
                        from.display()
                    ));
                }
                std::fs::rename(to, from).map_err(|e| format!("Failed to undo rename: {e}"))?;
                Ok(Some(Self::Rename {
                    from: from.clone(),
                    to: to.clone(),
                }))
            }
            Self::BulkRename { pairs } => {
                let reversed: Vec<(PathBuf, PathBuf)> = pairs
                    .iter()
                    .map(|(from, to)| (to.clone(), from.clone()))
                    .collect();
                rename_pairs_two_phase(&reversed)?;
                Ok(Some(Self::BulkRename {
                    pairs: pairs.clone(),
                }))
            }
            Self::Move { pairs } => {
                move_pairs_back(pairs, "undo move")?;
                Ok(Some(self.clone()))
            }
            Self::GroupIntoFolder { folder, pairs } => {
                move_pairs_back(pairs, "undo grouping")?;
                // Remove the created folder only if it is now empty (never delete newly added user
                // files). The files are back, so a folder that cannot go is only logged.
                if folder.is_dir()
                    && let Err(err) = std::fs::remove_dir(folder)
                    && err.kind() != std::io::ErrorKind::DirectoryNotEmpty
                {
                    eprintln!("Undo grouping: cannot remove {}: {err}", folder.display());
                }
                Ok(Some(self.clone()))
            }
            Self::Copy { created } => {
                // A copied link counts even when it points nowhere.
                let existing: Vec<PathBuf> = created
                    .iter()
                    .filter(|p| p.symlink_metadata().is_ok())
                    .cloned()
                    .collect();
                if !existing.is_empty() {
                    move_to_trash(&existing)?;
                }
                // Copy undo moves copies to Trash and is not directly redoable.
                Ok(None)
            }
            Self::CreateDir { path } => {
                check_still_created(path, std::fs::FileType::is_dir, "folder")?;
                // A folder the user has put files in since goes to Trash, not away for good.
                match std::fs::remove_dir(path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => {
                        move_to_trash(std::slice::from_ref(path))?;
                    }
                    Err(e) => return Err(format!("Failed to undo folder creation: {e}")),
                }
                Ok(Some(self.clone()))
            }
            Self::CreateFile { path } => {
                check_still_created(path, std::fs::FileType::is_file, "file")?;
                move_to_trash(std::slice::from_ref(path))?;
                Ok(Some(self.clone()))
            }
            Self::Trash { paths, since_secs } => {
                restore_trashed_since(paths, *since_secs)?;
                Ok(Some(self.clone()))
            }
        }
    }

    fn execute_redo(&self) -> Result<Self, String> {
        match self {
            Self::Rename { from, to } => {
                if from.symlink_metadata().is_err() {
                    return Err(format!(
                        "Cannot redo rename: \"{}\" no longer exists.",
                        from.display()
                    ));
                }
                if to.symlink_metadata().is_ok() {
                    return Err(format!(
                        "Cannot redo rename: \"{}\" already exists.",
                        to.display()
                    ));
                }
                std::fs::rename(from, to).map_err(|e| format!("Failed to redo rename: {e}"))?;
                Ok(self.clone())
            }
            Self::BulkRename { pairs } => {
                rename_pairs_two_phase(pairs)?;
                Ok(self.clone())
            }
            Self::Move { pairs } => {
                relocate_all(
                    pairs.iter().map(|(o, d)| (o.as_path(), d.as_path())),
                    "redo move",
                )?;
                Ok(self.clone())
            }
            Self::GroupIntoFolder { pairs, .. } => {
                // `relocate` recreates the folder as the first item's parent, after the checks.
                relocate_all(
                    pairs.iter().map(|(o, d)| (o.as_path(), d.as_path())),
                    "redo grouping",
                )?;
                Ok(self.clone())
            }
            Self::CreateDir { path } => {
                // A new folder: something there since (a link to a folder too) is an error.
                std::fs::create_dir(path)
                    .map_err(|e| format!("Failed to redo folder creation: {e}"))?;
                Ok(self.clone())
            }
            Self::CreateFile { path } => {
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                    .map_err(|e| format!("Failed to redo file creation: {e}"))?;
                Ok(self.clone())
            }
            Self::Copy { .. } => Err("Redoing an undone copy is not supported.".to_string()),
            // All or nothing, like the other redos: an item gone since the undo stops it
            // before anything moves (a failure part way would leave moved items without undo).
            Self::Trash { paths, .. } => {
                if let Some(gone) = paths.iter().find(|p| p.symlink_metadata().is_err()) {
                    return Err(format!(
                        "Cannot redo: \"{}\" no longer exists.",
                        gone.display()
                    ));
                }
                match trash_with_undo(paths) {
                    (Some(undo), Ok(())) => Ok(undo),
                    (_, Err(err)) => Err(err),
                    (None, Ok(())) => Err("Nothing was moved to the Trash.".to_string()),
                }
            }
        }
    }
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
        // Across drives: copy, then remove the original only once the copy is whole.
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            if let Err(err) = copy_tree(src, dst) {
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
        Err(e) => Err(format!("Cannot {what} of \"{}\": {e}", src.display())),
    }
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
        if let Err(err) = std::fs::rename(src, &tmp) {
            let unstage = staged.iter().zip(pairs).rev();
            let restore = unstage.map(|(tmp, (src, _))| (tmp.as_path(), src.as_path()));
            let error = format!("Failed to stage \"{}\": {err}", src.display());
            return Err(with_rollback(error, restore));
        }
        staged.push(tmp);
    }
    for (i, (tmp, (_, dst))) in staged.iter().zip(pairs).enumerate() {
        if let Err(err) = std::fs::rename(tmp, dst) {
            let finished = pairs[..i].iter().rev();
            let pending = staged[i..].iter().zip(&pairs[i..]);
            let restore = finished
                .map(|(src, dst)| (dst.as_path(), src.as_path()))
                .chain(pending.map(|(tmp, (src, _))| (tmp.as_path(), src.as_path())));
            let error = format!("Failed to rename to \"{}\": {err}", dst.display());
            return Err(with_rollback(error, restore));
        }
    }
    Ok(())
}

/// Every source exists, and every target is free, renamed away in the same batch, or the source
/// itself (a case-only rename on vfat / exfat).
fn check_rename_pairs(pairs: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    use std::collections::HashSet;
    use std::os::unix::fs::MetadataExt;
    let sources: HashSet<&Path> = pairs.iter().map(|(src, _)| src.as_path()).collect();
    for (src, dst) in pairs {
        let src_meta = std::fs::symlink_metadata(src)
            .map_err(|_| format!("\"{}\" no longer exists.", src.display()))?;
        if let Ok(dst_meta) = std::fs::symlink_metadata(dst)
            && !sources.contains(dst.as_path())
            && (dst_meta.dev(), dst_meta.ino()) != (src_meta.dev(), src_meta.ino())
        {
            return Err(format!("\"{}\" already exists.", dst.display()));
        }
    }
    Ok(())
}

/// Performs the `(from, to)` restoring renames and appends any that failed to `error`.
fn with_rollback<'a>(error: String, restore: impl Iterator<Item = (&'a Path, &'a Path)>) -> String {
    let failed: Vec<String> = restore
        .filter_map(|(from, to)| {
            let err = std::fs::rename(from, to).err()?;
            Some(format!(
                "\"{}\" is left at \"{}\" ({err})",
                to.display(),
                from.display()
            ))
        })
        .collect();
    if failed.is_empty() {
        error
    } else {
        format!("{error}; could not restore {}", failed.join(", "))
    }
}

/// Copies `src` to `dst` as the transfer queue does: links as links, and a socket, FIFO or
/// device is an error (reading a FIFO would wait forever).
fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(src)
        .map_err(|e| format!("reading \"{}\" failed: {e}", src.display()))?;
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
            copy_tree(&entry.path(), &dst.join(entry.file_name()))?;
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

    pub fn undo(&mut self) -> Result<String, String> {
        let Some(action) = self.undo_stack.pop() else {
            return Err("Nothing to undo.".to_string());
        };
        let label = action.label();
        match action.execute_undo() {
            Ok(Some(redo_action)) => {
                self.redo_stack.push(redo_action);
                Ok(format!("Undid {label}"))
            }
            Ok(None) => Ok(format!("Undid {label}")),
            // A failed entry is dropped, so the next Ctrl+Z reaches the action before it.
            Err(err) => Err(format!("{err} {label} was removed from the undo list.")),
        }
    }

    pub fn redo(&mut self) -> Result<String, String> {
        let Some(action) = self.redo_stack.pop() else {
            return Err("Nothing to redo.".to_string());
        };
        let label = action.label();
        match action.execute_redo() {
            Ok(undo_action) => {
                self.undo_stack.push(undo_action);
                Ok(format!("Redid {label}"))
            }
            Err(err) => Err(format!("{err} {label} was removed from the redo list.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs in a child process whose `XDG_DATA_HOME` is a scratch folder, so the test Trash is
    /// not the user's.
    #[test]
    fn undo_restores_what_delete_moved_to_trash_and_redo_trashes_it_again() {
        let Some(root) = std::env::var_os("FM_TRASH_UNDO_ROOT").map(PathBuf::from) else {
            let root = scratch_dir("trash-undo");
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "undo::tests::undo_restores_what_delete_moved_to_trash_and_redo_trashes_it_again",
                    "--nocapture",
                ])
                .env("FM_TRASH_UNDO_ROOT", &root)
                .env("XDG_DATA_HOME", root.join("data"))
                .status()
                .unwrap();
            let _ = std::fs::remove_dir_all(&root);
            assert!(status.success());
            return;
        };
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let (a, b) = (work.join("a.txt"), work.join("b.txt"));
        // An older a.txt in the Trash, from a delete before this one: undo leaves it there.
        std::fs::write(&a, "old").unwrap();
        move_to_trash(std::slice::from_ref(&a)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));

        std::fs::write(&a, "new").unwrap();
        std::fs::write(&b, "b").unwrap();
        let (undo, result) = trash_with_undo(&[a.clone(), b.clone()]);
        result.unwrap();
        assert!(!a.exists() && !b.exists());
        let mut history = UndoHistory::default();
        history.push(undo.unwrap());

        assert_eq!(history.undo().unwrap(), "Undid Move 2 item(s) to Trash");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "new");
        assert!(b.exists());
        let in_trash = || file_manager_platform::list_trash_items().unwrap().len();
        assert_eq!(in_trash(), 1, "the older a.txt stays in the Trash");

        history.redo().unwrap();
        assert!(!a.exists() && !b.exists());
        assert_eq!(in_trash(), 3);
        history.undo().unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "new");
        assert_eq!(in_trash(), 1);

        // Redo with an item gone moves nothing, so nothing is trashed without an undo.
        std::fs::remove_file(&b).unwrap();
        let err = history.redo().unwrap_err();
        assert!(err.contains("no longer exists"), "{err}");
        assert!(a.exists());
        assert_eq!(in_trash(), 1);
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm-two-phase-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_move_undo_across_drives_brings_links_back_as_links() {
        let here = scratch_dir("undo-xdev");
        let there =
            std::path::Path::new("/dev/shm").join(format!("fm-undo-xdev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&there);
        std::fs::create_dir_all(there.join("dir")).unwrap();
        std::fs::write(there.join("dir/f"), "F").unwrap();
        std::os::unix::fs::symlink("f", there.join("dir/link")).unwrap();
        std::os::unix::fs::symlink("nowhere", there.join("dangling")).unwrap();
        let mut history = UndoHistory::default();
        history.push(UndoAction::Move {
            pairs: vec![
                (here.join("dir"), there.join("dir")),
                (here.join("dangling"), there.join("dangling")),
            ],
        });
        let result = history.undo();
        let gone =
            !there.join("dir").exists() && there.join("dangling").symlink_metadata().is_err();
        std::fs::remove_dir_all(&there).unwrap();
        result.unwrap();
        assert!(gone);
        assert_eq!(
            std::fs::read_link(here.join("dir/link")).unwrap(),
            Path::new("f")
        );
        assert_eq!(
            std::fs::read_link(here.join("dangling")).unwrap(),
            Path::new("nowhere")
        );
        assert_eq!(std::fs::read_to_string(here.join("dir/f")).unwrap(), "F");
    }

    #[test]
    fn a_move_undo_that_fails_part_way_puts_back_what_it_moved() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = scratch_dir("undo-rollback");
        std::fs::create_dir_all(dir.join("locked")).unwrap();
        std::fs::create_dir_all(dir.join("to")).unwrap();
        std::fs::write(dir.join("to/a"), "A").unwrap();
        std::fs::write(dir.join("to/b"), "B").unwrap();
        // Undo moves the last pair first: b goes back, then a cannot enter the locked folder.
        let pairs = vec![
            (dir.join("locked/a"), dir.join("to/a")),
            (dir.join("b"), dir.join("to/b")),
        ];
        std::fs::set_permissions(dir.join("locked"), std::fs::Permissions::from_mode(0o500))
            .unwrap();
        let mut history = UndoHistory::default();
        history.push(UndoAction::Move { pairs });
        let result = history.undo();
        std::fs::set_permissions(dir.join("locked"), std::fs::Permissions::from_mode(0o700))
            .unwrap();
        assert!(result.is_err());
        assert_eq!(names_in(&dir.join("to")), ["a", "b"]);
        assert!(!dir.join("b").exists());
    }

    #[test]
    fn rename_undo_and_redo_handle_a_link_that_points_nowhere() {
        let dir = scratch_dir("dangling");
        std::os::unix::fs::symlink("missing-target", dir.join("b")).unwrap();
        let mut history = UndoHistory::default();
        history.push(UndoAction::Rename {
            from: dir.join("a"),
            to: dir.join("b"),
        });
        history.undo().unwrap();
        assert_eq!(names_in(&dir), ["a"]);
        history.redo().unwrap();
        assert_eq!(names_in(&dir), ["b"]);
        // A dangling link in the way is still in the way.
        std::os::unix::fs::symlink("missing-target", dir.join("a")).unwrap();
        assert!(history.undo().is_err());
        assert_eq!(names_in(&dir), ["a", "b"]);
    }

    #[test]
    fn undoing_a_creation_refuses_what_replaced_or_removed_it() {
        let dir = std::env::temp_dir().join(format!("fm-undo-create-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("elsewhere")).unwrap();

        // A created folder replaced by a link to a folder: the link stays.
        let folder = dir.join("made");
        std::os::unix::fs::symlink(dir.join("elsewhere"), &folder).unwrap();
        let err = UndoAction::CreateDir {
            path: folder.clone(),
        }
        .execute_undo()
        .unwrap_err();
        let link_kept = folder.symlink_metadata().unwrap().file_type().is_symlink();

        // A created file that is gone: an error, not "undone".
        let file = dir.join("gone.txt");
        let gone = UndoAction::CreateFile { path: file }.execute_undo();

        // An empty created folder is removed.
        let empty = dir.join("empty");
        std::fs::create_dir(&empty).unwrap();
        let undone = UndoAction::CreateDir {
            path: empty.clone(),
        }
        .execute_undo();
        let empty_removed = !empty.exists();

        std::fs::remove_dir_all(&dir).unwrap();
        assert!(err.contains("no longer the folder"), "{err}");
        assert!(link_kept);
        assert!(gone.unwrap_err().contains("no longer exists"));
        assert!(undone.is_ok());
        assert!(empty_removed);
    }

    #[test]
    fn two_phase_rename_swaps_names() {
        let dir = scratch_dir("swap");
        std::fs::write(dir.join("a"), "A").unwrap();
        std::fs::write(dir.join("b"), "B").unwrap();
        let pairs = [
            (dir.join("a"), dir.join("b")),
            (dir.join("b"), dir.join("a")),
        ];
        rename_pairs_two_phase(&pairs).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a")).unwrap(), "B");
        assert_eq!(std::fs::read_to_string(dir.join("b")).unwrap(), "A");
        assert_eq!(names_in(&dir), ["a", "b"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bulk_undo_and_redo_rename_nothing_when_an_item_is_gone_or_a_name_is_taken() {
        let dir = scratch_dir("bulk-undo");
        std::fs::write(dir.join("a"), "A").unwrap();
        std::fs::write(dir.join("b"), "B").unwrap();
        let pairs = vec![
            (dir.join("a"), dir.join("x")),
            (dir.join("b"), dir.join("y")),
        ];
        rename_pairs_two_phase(&pairs).unwrap();
        let mut history = UndoHistory::default();
        history.push(UndoAction::BulkRename {
            pairs: pairs.clone(),
        });

        // A new "a" was made after the rename: undo must not replace it.
        std::fs::write(dir.join("a"), "new A").unwrap();
        let err = history.undo().unwrap_err();
        assert!(err.contains("already exists"), "{err}");
        assert_eq!(names_in(&dir), ["a", "x", "y"]);
        assert_eq!(std::fs::read_to_string(dir.join("a")).unwrap(), "new A");
        // The failed entry was dropped.
        assert_eq!(history.undo().unwrap_err(), "Nothing to undo.");

        // "x" is gone: undo must not restore only "y".
        std::fs::remove_file(dir.join("a")).unwrap();
        std::fs::remove_file(dir.join("x")).unwrap();
        history.push(UndoAction::BulkRename { pairs });
        let err = history.undo().unwrap_err();
        assert!(err.contains("no longer exists"), "{err}");
        assert_eq!(names_in(&dir), ["y"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn redo_of_a_move_with_an_item_gone_moves_nothing() {
        let dir = scratch_dir("redo-partial");
        std::fs::create_dir_all(dir.join("to")).unwrap();
        std::fs::write(dir.join("a"), "A").unwrap();
        std::fs::write(dir.join("b"), "B").unwrap();
        let pairs = vec![
            (dir.join("a"), dir.join("to/a")),
            (dir.join("b"), dir.join("to/b")),
        ];
        let mut history = UndoHistory::default();
        history.push(UndoAction::Move {
            pairs: pairs.clone(),
        });
        // Undo with the moved items not where the move put them: nothing to move back.
        let err = history.undo().unwrap_err();
        assert!(err.contains("no longer exists"), "{err}");
        assert!(
            err.ends_with("Move 2 item(s) was removed from the undo list."),
            "{err}"
        );
        assert_eq!(names_in(&dir), ["a", "b", "to"]);
        std::fs::rename(dir.join("a"), dir.join("to/a")).unwrap();
        std::fs::rename(dir.join("b"), dir.join("to/b")).unwrap();
        history.push(UndoAction::Move { pairs });

        history.undo().unwrap();
        std::fs::remove_file(dir.join("a")).unwrap();
        let err = history.redo().unwrap_err();
        assert!(err.contains("no longer exists"), "{err}");
        assert_eq!(names_in(&dir), ["b", "to"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_phase_rename_failure_restores_every_source() {
        let dir = scratch_dir("rollback");
        std::fs::write(dir.join("a"), "A").unwrap();
        std::fs::write(dir.join("b"), "B").unwrap();
        // The first pair completes; the second cannot (its target folder is missing).
        let pairs = [
            (dir.join("a"), dir.join("x")),
            (dir.join("b"), dir.join("missing").join("y")),
        ];
        let err = rename_pairs_two_phase(&pairs).unwrap_err();
        assert!(err.starts_with("Failed to rename to"), "{err}");
        assert!(!err.contains("could not restore"), "{err}");
        assert_eq!(names_in(&dir), ["a", "b"]);
        assert_eq!(std::fs::read_to_string(dir.join("a")).unwrap(), "A");
        assert_eq!(std::fs::read_to_string(dir.join("b")).unwrap(), "B");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn undo_and_redo_rename_and_move_round_trip() {
        let root =
            std::env::temp_dir().join(format!("file_manager_undo_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir_a = root.join("A");
        let dir_b = root.join("B");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let f1 = dir_a.join("old.txt");
        let f2 = dir_a.join("new.txt");
        std::fs::write(&f1, b"hello").unwrap();
        std::fs::rename(&f1, &f2).unwrap();

        let mut hist = UndoHistory::default();
        hist.push(UndoAction::Rename {
            from: f1.clone(),
            to: f2.clone(),
        });

        hist.undo().unwrap();
        assert!(f1.exists() && !f2.exists());

        hist.redo().unwrap();
        assert!(f2.exists() && !f1.exists());

        let moved = dir_b.join("new.txt");
        std::fs::rename(&f2, &moved).unwrap();
        hist.push(UndoAction::Move {
            pairs: vec![(f2.clone(), moved.clone())],
        });
        hist.undo().unwrap();
        assert!(f2.exists() && !moved.exists());
        hist.redo().unwrap();
        assert!(moved.exists() && !f2.exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn undo_and_redo_group_into_folder_round_trip() {
        let root = std::env::temp_dir().join(format!(
            "file_manager_undo_group_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let f1 = root.join("a.txt");
        let f2 = root.join("b.txt");
        std::fs::write(&f1, b"1").unwrap();
        std::fs::write(&f2, b"2").unwrap();

        let grouped_dir = root.join("Grouped");
        std::fs::create_dir(&grouped_dir).unwrap();
        let d1 = grouped_dir.join("a.txt");
        let d2 = grouped_dir.join("b.txt");
        std::fs::rename(&f1, &d1).unwrap();
        std::fs::rename(&f2, &d2).unwrap();

        let mut hist = UndoHistory::default();
        hist.push(UndoAction::GroupIntoFolder {
            folder: grouped_dir.clone(),
            pairs: vec![(f1.clone(), d1.clone()), (f2.clone(), d2.clone())],
        });

        hist.undo().unwrap();
        assert!(f1.exists() && f2.exists());
        assert!(!grouped_dir.exists());

        hist.redo().unwrap();
        assert!(grouped_dir.is_dir() && d1.exists() && d2.exists());
        assert!(!f1.exists() && !f2.exists());

        let _ = std::fs::remove_dir_all(&root);
    }
}
