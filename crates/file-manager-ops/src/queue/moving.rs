//! Moving one entry: a rename, a merge into an existing folder, or a copy and delete across
//! filesystems.

use super::*;

/// Moves `src` to `dest` and records each `(source, target)` moved in `written`. A folder
/// moved onto a folder is merged item by item, so what is skipped stays in the source; else
/// one rename, or across filesystems a copy, then the source is deleted (a folder item by item,
/// see [`move_folder_across_devices`]).
pub(super) fn move_entry(
    state: &mut WorkerState,
    src: &Path,
    target: Target,
    written: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    let dest = &target.path;
    // Each item of a merged folder too: a rename is quick, but there can be many.
    state.check_pause_or_cancel()?;
    let src_is_folder = fs::symlink_metadata(src).is_ok_and(|m| m.is_dir());
    if src_is_folder && dest.is_dir() {
        transfer_dir_contents(state, src, dest, |state, from, to| {
            move_entry(state, from, to, written)
        })?;
        return remove_emptied_source(src);
    }
    if let Some(placed) = rename_for_move(state, src, &target)? {
        state.current_item = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        state.count_done(&placed);
        written.push((src.to_path_buf(), placed));
        return Ok(());
    }
    if src_is_folder {
        move_folder_across_devices(state, src, dest, written)
    } else {
        move_file_across_devices(state, src, target, written)
    }
}

/// Return the path used for undo, or `None` if the move needs a cross-device copy.
/// On failure put back only this rename's destination. The copy path handles its own
/// overwrite once it has finished writing the temporary file.
fn rename_for_move(
    state: &mut WorkerState,
    src: &Path,
    target: &Target,
) -> Result<Option<PathBuf>, WorkerStop> {
    if target.keep_both {
        return match target.rename_to_free_sibling(src) {
            Ok(path) => Ok(Some(path)),
            Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => Ok(None),
            Err(e) => Err(WorkerStop::Failed(format!(
                "Failed moving \"{}\": {e}",
                src.display()
            ))),
        };
    }
    let prior = state.replaced.len();
    let dest = trash_overwritten(state, &target.path)?;
    let Err(error) = fs::rename(src, &dest) else {
        return Ok(Some(dest));
    };
    let failure = format!("Failed moving \"{}\": {error}", src.display());
    if let Some(item) = state.replaced.get(prior) {
        file_manager_platform::restore_deleted_items(std::slice::from_ref(item)).map_err(
            |restore| {
                WorkerStop::Failed(format!(
                    "{failure}. Could not restore \"{}\" from Trash: {restore}",
                    dest.display()
                ))
            },
        )?;
        state.replaced.pop();
    }
    match error.kind() {
        std::io::ErrorKind::CrossesDevices => Ok(None),
        _ => Err(WorkerStop::Failed(failure)),
    }
}

/// Moves non-folder `src` to `dest` on another filesystem: a copy, then the source is deleted.
/// A socket, FIFO or device is left out by the copy and stays, so it is not recorded.
fn move_file_across_devices(
    state: &mut WorkerState,
    src: &Path,
    mut target: Target,
    written: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    copy_entry(state, src, &mut target, None)?;
    if fs::symlink_metadata(src).is_ok_and(|m| m.is_file() || m.is_symlink()) {
        fs::remove_file(src).map_err(|e| {
            WorkerStop::Failed(format!(
                "Copied \"{}\" to the destination, but removing the original failed: {e}",
                src.display()
            ))
        })?;
        written.push((src.to_path_buf(), target.path));
    }
    Ok(())
}

/// Moves folder `src` to the new path `dest` on another filesystem: creates `dest` and moves
/// each item into it, then removes `src`. Once `src` is gone the folder is recorded as one pair;
/// when something stays (left out, or the job failed or was cancelled part way) the items that
/// did move are recorded, so undo can bring them back, and a `dest` nothing reached is removed.
fn move_folder_across_devices(
    state: &mut WorkerState,
    src: &Path,
    dest: &Path,
    written: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    fs::create_dir(dest).map_err(|e| {
        WorkerStop::Failed(format!(
            "Failed creating folder \"{}\": {e}",
            dest.display()
        ))
    })?;
    let mut moved = Vec::new();
    let result = transfer_dir_contents(state, src, dest, |state, from, to| {
        move_entry(state, from, to, &mut moved)
    });
    let removed = fs::remove_dir(src);
    if removed.is_ok() {
        written.push((src.to_path_buf(), dest.to_path_buf()));
    } else if moved.is_empty()
        && let Err(err) = fs::remove_dir(dest)
    {
        eprintln!(
            "file-manager: cannot remove the unused folder {}: {err}",
            dest.display()
        );
    }
    written.extend(removed.is_err().then_some(moved).into_iter().flatten());
    result?;
    match removed {
        Err(e) if e.kind() != std::io::ErrorKind::DirectoryNotEmpty => {
            Err(WorkerStop::Failed(format!(
                "Moved the contents of \"{}\", but removing the folder failed: {e}",
                src.display()
            )))
        }
        _ => Ok(()),
    }
}

/// Removes a source folder whose items were all merged into the target; one that still holds
/// skipped items stays.
fn remove_emptied_source(src: &Path) -> Result<(), WorkerStop> {
    match fs::remove_dir(src) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => Ok(()),
        Err(e) => Err(WorkerStop::Failed(format!(
            "Moved the contents of \"{}\", but removing the folder failed: {e}",
            src.display()
        ))),
    }
}
