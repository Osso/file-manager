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
    dest: &Path,
    written: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    // Each item of a merged folder too: a rename is quick, but there can be many.
    state.check_pause_or_cancel()?;
    let src_is_folder = fs::symlink_metadata(src).is_ok_and(|m| m.is_dir());
    if src_is_folder && dest.is_dir() {
        transfer_dir_contents(state, TransferKind::Move, src, dest, written)?;
        return remove_emptied_source(src);
    }
    // A destination already there goes to the Trash first, so undo restores it instead of
    // the rename replacing it for good; from here on the Trash's recorded path is the
    // destination being written.
    let dest = if fs::symlink_metadata(dest).is_ok() {
        trash_overwritten(state, dest)?
    } else {
        dest.to_path_buf()
    };
    match fs::rename(src, &dest) {
        Ok(()) => {
            written.push((src.to_path_buf(), dest.clone()));
            state.current_item = src
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            state.count_done(&dest);
            return Ok(());
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return Err(WorkerStop::Failed(format!(
                "Failed moving \"{}\": {e}",
                src.display()
            )));
        }
        Err(_) => {}
    }
    if src_is_folder {
        move_folder_across_devices(state, src, &dest, written)
    } else {
        move_file_across_devices(state, src, &dest, written)
    }
}

/// Moves non-folder `src` to `dest` on another filesystem: a copy, then the source is deleted.
/// A socket, FIFO or device is left out by the copy and stays, so it is not recorded.
fn move_file_across_devices(
    state: &mut WorkerState,
    src: &Path,
    dest: &Path,
    written: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    copy_entry(state, src, dest, &mut Vec::new())?;
    if fs::symlink_metadata(src).is_ok_and(|m| m.is_file() || m.is_symlink()) {
        fs::remove_file(src).map_err(|e| {
            WorkerStop::Failed(format!(
                "Copied \"{}\" to the destination, but removing the original failed: {e}",
                src.display()
            ))
        })?;
        written.push((src.to_path_buf(), dest.to_path_buf()));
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
    let result = transfer_dir_contents(state, TransferKind::Move, src, dest, &mut moved);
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
