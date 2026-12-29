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
    mut target: Target,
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
        return remove_emptied_source(state, src, dest);
    }
    match target.publish(state, src, src)? {
        Placement::Written(placed) => {
            state.current_item = src
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            state.count_done(&placed.path);
            written.push((src.to_path_buf(), placed.path));
        }
        Placement::Skipped => state.count_done(src),
        Placement::CrossDevice if src_is_folder => {
            return move_folder_across_devices(state, src, &target.path, written);
        }
        Placement::CrossDevice => return move_file_across_devices(state, src, target, written),
    }
    Ok(())
}

/// Moves non-folder `src` to `dest` on another filesystem: a copy, then the source is deleted.
/// A socket, FIFO or device is left out by the copy and stays, so it is not recorded. When the
/// source changed during the copy or cannot be deleted, it stays and the copy is taken back.
fn move_file_across_devices(
    state: &mut WorkerState,
    src: &Path,
    mut target: Target,
    written: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), WorkerStop> {
    let stamp = SourceStamp::read(src).map_err(WorkerStop::Failed)?;
    let prior = state.replaced.len();
    let mut copies = Vec::new();
    copy_entry(state, src, &mut target, Some(&mut copies))?;
    let Some(copy) = copies.pop() else {
        return Ok(());
    };
    let removed = stamp.check_unchanged().and_then(|()| {
        fs::remove_file(src)
            .map_err(|e| format!("Removing the original \"{}\" failed: {e}", src.display()))
    });
    if let Err(failure) = removed {
        return Err(WorkerStop::Failed(
            match take_back_copy(state, &copy, prior) {
                Ok(()) => failure,
                Err(err) => format!("{failure}. {err}"),
            },
        ));
    }
    written.push((src.to_path_buf(), copy.path));
    Ok(())
}

/// Removes the published `copy` of a source that stays, then restores the file it replaced:
/// the entry past `prior` in `state.replaced`. An item another program put there is left.
fn take_back_copy(state: &mut WorkerState, copy: &CopiedItem, prior: usize) -> Result<(), String> {
    if copy.check_present()? {
        fs::remove_file(&copy.path)
            .map_err(|e| format!("Cannot remove the copy \"{}\": {e}", copy.path.display()))?;
    }
    restore_replaced_since(state, prior)
        .map_err(|e| format!("Cannot restore \"{}\": {e}", copy.path.display()))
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
fn remove_emptied_source(
    state: &mut WorkerState,
    src: &Path,
    dest: &Path,
) -> Result<(), WorkerStop> {
    match fs::remove_dir(src) {
        Ok(()) => {
            state
                .merged_folders
                .push((src.to_path_buf(), dest.to_path_buf()));
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => Ok(()),
        Err(e) => Err(WorkerStop::Failed(format!(
            "Moved the contents of \"{}\", but removing the folder failed: {e}",
            src.display()
        ))),
    }
}
