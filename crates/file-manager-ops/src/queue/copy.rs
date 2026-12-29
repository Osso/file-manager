//! Copying one entry: files in chunks with progress, links as links, folders entry by entry.

use super::*;

/// Records each new folder, file or link for undo. `None` skips recording inside a
/// new folder or during a cross-device move. A merged folder is not recorded, only
/// what was written into it, so undo never removes files that were there before. A link is
/// copied as a link, like `cp -r`. A socket, FIFO or device is left out (reading a FIFO would
/// wait forever) and named when the job ends. Returns false for a skipped entry:
/// a cross-device move must leave that source in place.
pub(super) fn copy_entry(
    state: &mut WorkerState,
    src: &Path,
    target: &mut Target,
    mut written: Option<&mut Vec<CopiedItem>>,
) -> Result<bool, WorkerStop> {
    state.check_pause_or_cancel()?;
    let meta = fs::symlink_metadata(src)
        .map_err(|e| WorkerStop::Failed(format!("Failed inspecting \"{}\": {e}", src.display())))?;

    if meta.is_dir() {
        let merging = prepare_folder(target)?;
        let dst = &target.path;
        // A new folder is recorded as a whole, even when the copy stops part way.
        if !merging && let Some(items) = written.take() {
            let folder = CopiedItem::record(dst).map_err(WorkerStop::Failed)?;
            record_copy(state, items, folder, None);
        }
        transfer_dir_contents(state, src, dst, |state, from, mut to| {
            copy_entry(state, from, &mut to, written.as_deref_mut()).map(|_| ())
        })?;
        Ok(true)
    } else if meta.is_symlink() {
        copy_link(state, src, target, written)
    } else if meta.is_file() {
        copy_file_chunked(state, src, target, written)
    } else {
        state.left_out.special.push(src.to_path_buf());
        state.count_done(src);
        Ok(false)
    }
}

/// Create a folder or merge into an existing one. A copy onto itself must
/// claim a fresh sibling even if another folder appeared during the copy.
fn prepare_folder(target: &mut Target) -> Result<bool, WorkerStop> {
    let failed = |e| {
        WorkerStop::Failed(format!(
            "Failed creating folder \"{}\": {e}",
            target.path.display()
        ))
    };
    if target.keep_both {
        target.path =
            keep_both::claim_sibling(&target.path, |path| fs::create_dir(path)).map_err(failed)?;
        return Ok(false);
    }
    let merging = target.path.is_dir();
    fs::create_dir_all(&target.path).map_err(failed)?;
    Ok(merging)
}

/// Creates at `dst` a link with the same target text as the link `src`. Like a file, it is made
/// beside `dst` and renamed over it, so a link is replaced, not followed; a file or link
/// already there goes to the Trash first, so undo can restore it.
fn copy_link(
    state: &mut WorkerState,
    src: &Path,
    target: &mut Target,
    written: Option<&mut Vec<CopiedItem>>,
) -> Result<bool, WorkerStop> {
    let dst = &target.path;
    let link_text = fs::read_link(src).map_err(|e| {
        WorkerStop::Failed(format!("Failed reading link \"{}\": {e}", src.display()))
    })?;
    let part = partial_path(dst);
    let linked = std::os::unix::fs::symlink(&link_text, &part).map_err(|e| {
        WorkerStop::Failed(format!("Failed creating link \"{}\": {e}", dst.display()))
    });
    linked?;
    place_copy(state, src, &part, target, written)
}

/// Copies or moves the entries of folder `src` into the existing folder `dst`, asking about
/// each file that is already there. An entry that fails does not stop the others: the error
/// names each failed one once all are done. Cancel still stops at once.
pub(super) fn transfer_dir_contents(
    state: &mut WorkerState,
    src: &Path,
    dst: &Path,
    mut transfer: impl FnMut(&mut WorkerState, &Path, Target) -> Result<(), WorkerStop>,
) -> Result<(), WorkerStop> {
    let entries = fs::read_dir(src).map_err(|e| {
        WorkerStop::Failed(format!("Failed listing folder \"{}\": {e}", src.display()))
    })?;
    let mut failures = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| {
            WorkerStop::Failed(format!(
                "Failed reading entry in \"{}\": {e}",
                src.display()
            ))
        });
        let done = entry.and_then(|entry| {
            let child_src = entry.path();
            match child_target(state, &child_src, dst.join(entry.file_name()))? {
                Some(target) => transfer(state, &child_src, target),
                None => Ok(()),
            }
        });
        match done {
            Ok(()) => {}
            Err(WorkerStop::Failed(err)) => failures.push(err),
            Err(stop) => return Err(stop),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(WorkerStop::Failed(failures.join("; ")))
    }
}

/// Where a folder's child `src` goes when the folder is merged into one at `planned`'s
/// parent: `planned` when free or a folder to merge into (an error when it leads back into
/// `src`), the conflict prompt's answer for a file there, `None` (left out) for a file/folder
/// mismatch or a skip.
fn child_target(
    state: &mut WorkerState,
    src: &Path,
    planned: PathBuf,
) -> Result<Option<Target>, WorkerStop> {
    let is_folder = fs::symlink_metadata(src).is_ok_and(|m| m.is_dir());
    resolve_destination(state, src, planned, is_folder)
}

/// Copies one file; on failure or cancel the partial target is removed.
fn copy_file_chunked(
    state: &mut WorkerState,
    src: &Path,
    target: &mut Target,
    written: Option<&mut Vec<CopiedItem>>,
) -> Result<bool, WorkerStop> {
    let dst = &target.path;
    state.current_item = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| src.display().to_string());
    state.emit_progress(TransferStatus::Running, false);

    let mut reader = File::open(src)
        .map_err(|e| WorkerStop::Failed(format!("Failed opening \"{}\": {e}", src.display())))?;
    // Written beside the target, then renamed over it: a file or link already there stays
    // untouched until the copy is complete (a link is replaced, not written through).
    let part = partial_path(dst);
    let mut writer = File::create(&part)
        .map_err(|e| WorkerStop::Failed(format!("Failed creating \"{}\": {e}", dst.display())))?;
    let copied = stream_file(state, src, dst, &mut reader, &mut writer)
        .and_then(|()| keep_permissions(state, &reader, &writer, dst));
    drop(writer);
    if let Err(error) = copied {
        remove_part(&part);
        return Err(error);
    }
    place_copy(state, src, &part, target, written)
}

/// Record the staged item before publishing it. The destination may be replaced
/// while another item in this job is still waiting for a conflict decision.
fn place_copy(
    state: &mut WorkerState,
    src: &Path,
    part: &Path,
    target: &mut Target,
    written: Option<&mut Vec<CopiedItem>>,
) -> Result<bool, WorkerStop> {
    let result = target.publish(state, src, part);
    if !matches!(result, Ok(Placement::Written(_))) {
        remove_part(part);
    }
    let placed = match result? {
        Placement::Written(copy) => Some(copy),
        Placement::Skipped => None,
        Placement::CrossDevice => {
            return Err(WorkerStop::Failed(format!(
                "Cannot rename staged copy across filesystems: {}",
                part.display()
            )));
        }
    };
    let published = placed.is_some();
    if let (Some(items), Some(copy)) = (written, placed) {
        record_copy(state, items, copy, target.trashed.as_ref());
    }
    state.files_done = state.files_done.saturating_add(1);
    state.emit_progress(TransferStatus::Running, false);
    Ok(published)
}

/// Records `copy` for undo; `trashed` is what it replaced. Sources of one name from different
/// folders can meet at one destination: a copy that replaced an earlier copy of this job takes
/// over its record, and one inside a folder this job made goes with that folder. Undo then has
/// nothing to restore for it, so what it replaced only stays in the Trash.
fn record_copy(
    state: &mut WorkerState,
    items: &mut Vec<CopiedItem>,
    copy: CopiedItem,
    trashed: Option<&CopiedItem>,
) {
    let in_new_folder = items
        .iter()
        .any(|item| item.path != copy.path && copy.path.starts_with(&item.path));
    let replaced_own = trashed.is_some_and(|old| {
        items
            .iter()
            .any(|item| item.path == copy.path && item.same_file(old))
    });
    if trashed.is_some() && (in_new_folder || replaced_own) {
        state.replaced.pop();
    }
    if !in_new_folder {
        items.retain(|item| item.path != copy.path);
        items.push(copy);
    }
}

/// Removes the partial item at `part` after a failed copy or link; a missing one is fine.
fn remove_part(part: &Path) {
    if let Err(err) = fs::remove_file(part)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!(
            "file-manager: cannot remove the partial item {}: {err}",
            part.display()
        );
    }
}

/// A hidden sibling of `dst` that a copy is written to before it replaces `dst`. It does not
/// repeat the name, so it fits wherever a 255-byte name does.
fn partial_path(dst: &Path) -> PathBuf {
    dst.with_file_name(format!(".file-manager-{}.part", Uuid::new_v4().simple()))
}

/// Gives the copy the source's permission bits (an executable stays executable). A filesystem
/// without Unix permissions (vfat, exfat, some FUSE) refuses that (EPERM, EOPNOTSUPP or
/// EINVAL): the copy is kept with the drive's default mode and recorded for the finished
/// row's warning. Any other error fails the file.
fn keep_permissions(
    state: &mut WorkerState,
    reader: &File,
    writer: &File,
    dst: &Path,
) -> Result<(), WorkerStop> {
    let permissions = reader
        .metadata()
        .map_err(|e| WorkerStop::Failed(format!("Failed reading \"{}\": {e}", dst.display())))?
        .permissions();
    record_permission_result(
        &mut state.permissions_not_kept,
        dst,
        writer.set_permissions(permissions),
    )
}

/// Records the outcome of setting a copy's permission bits: a drive that refuses them
/// (see [`drive_rejects_permissions`]) adds `dst` to `not_kept` and the copy goes on; any
/// other error fails the file. This is the test seam for a refusing drive: callers pass the
/// `set_permissions` result, so a test fabricates it without a vfat mount.
pub(super) fn record_permission_result(
    not_kept: &mut Vec<PathBuf>,
    dst: &Path,
    result: Result<(), std::io::Error>,
) -> Result<(), WorkerStop> {
    match result {
        Ok(()) => Ok(()),
        Err(err) if drive_rejects_permissions(&err) => {
            not_kept.push(dst.to_path_buf());
            Ok(())
        }
        Err(err) => Err(WorkerStop::Failed(format!(
            "Failed setting permissions on \"{}\": {err}",
            dst.display()
        ))),
    }
}

/// Whether a `set_permissions` error means the drive has no Unix permission bits to set
/// (EPERM, EOPNOTSUPP, EINVAL). Test seam: fabricate these codes with `io::Error::from_raw_os_error`.
fn drive_rejects_permissions(err: &std::io::Error) -> bool {
    matches!(err.raw_os_error(), Some(1 | 22 | 95)) // EPERM, EINVAL, EOPNOTSUPP
}

/// Copies `reader` into `writer` in chunks, honouring pause and cancel.
fn stream_file(
    state: &mut WorkerState,
    src: &Path,
    dst: &Path,
    reader: &mut File,
    writer: &mut File,
) -> Result<(), WorkerStop> {
    const CHUNK_SIZE: usize = 1024 * 1024; // 1 MiB buffered stream

    let mut buf = vec![0u8; CHUNK_SIZE];
    loop {
        state.check_pause_or_cancel()?;
        let read = reader.read(&mut buf).map_err(|e| {
            WorkerStop::Failed(format!("Failed reading \"{}\": {e}", src.display()))
        })?;
        if read == 0 {
            break;
        }
        writer.write_all(&buf[..read]).map_err(|e| {
            WorkerStop::Failed(format!("Failed writing \"{}\": {e}", dst.display()))
        })?;
        state.bytes_done = state.bytes_done.saturating_add(read as u64);
        state.emit_progress(TransferStatus::Running, false);
    }

    writer
        .flush()
        .map_err(|e| WorkerStop::Failed(format!("Failed flushing \"{}\": {e}", dst.display())))
}
