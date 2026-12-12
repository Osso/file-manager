//! Directory traversal and Linux filesystem accounting.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::{DiskScanEvent, HardLinks, TempContents, TempNode, WalkCounters};
use crate::tree::{NodeFlags, modified_secs};
use rayon::prelude::*;

fn is_linux_virtual_pseudo_dir(path: &Path) -> bool {
    matches!(path.to_str(), Some("/proc" | "/sys" | "/dev" | "/run"))
}

pub(super) struct WalkContext<'a, F> {
    /// Mount points of other filesystems, left out of a volume scan; empty in a folder scan.
    pub(super) other_mounts: HashSet<PathBuf>,
    pub(super) cancel: &'a Arc<AtomicBool>,
    pub(super) counters: &'a Arc<WalkCounters>,
    pub(super) started: Instant,
    pub(super) on_event: &'a Arc<F>,
    /// Only the first path to a multiply-linked file adds its size, like `du`.
    pub(super) hard_links: Mutex<HardLinks>,
    /// `(dev, ino)` of each folder walked: a bind mount shows a folder again under another
    /// path, which then lists as an empty folder instead of counting it twice.
    pub(super) seen_dirs: Mutex<HashSet<(u64, u64)>>,
}

/// Lists the folder `dir_path`, whose `(dev, ino)` is `dir`, and every folder below it; a
/// folder already walked under another path (a bind mount) lists as empty.
pub(super) fn walk_dir_recursive<F>(
    dir_path: &Path,
    dir: (u64, u64),
    context: &WalkContext<'_, F>,
    depth: u16,
) -> (Vec<TempNode>, bool)
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    if context.cancel.load(Ordering::Relaxed) {
        return (Vec::new(), false);
    }
    // Deeper folders are not read: they count, and show, as folders that could not be read.
    if depth > 128 {
        context.counters.denied.fetch_add(1, Ordering::Relaxed);
        return (Vec::new(), true);
    }
    // Checked after the depth cap, so a path too deep to read does not take the folder from
    // a path that can read it.
    if !is_first_walk(dir, context) {
        return (Vec::new(), false);
    }

    // A folder removed since its parent was listed is simply gone; any other error leaves it
    // shown, and counted, as not read.
    let entries = match std::fs::read_dir(dir_path) {
        Ok(rd) => rd,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), false),
        Err(_) => {
            context.counters.denied.fetch_add(1, Ordering::Relaxed);
            return (Vec::new(), true);
        }
    };

    let (mut files, subdirs, incomplete) = collect_directory_entries(entries, dir.0, context);
    if incomplete {
        context.counters.denied.fetch_add(1, Ordering::Relaxed);
    }

    context
        .counters
        .maybe_report(context.started, context.on_event.as_ref(), Some(dir_path));

    let scanned: Vec<TempNode> = subdirs
        .into_par_iter()
        .map(|(name, child_path, modified_ts, mut flags, dir)| {
            let (children, denied) = walk_dir_recursive(&child_path, dir, context, depth + 1);
            if denied {
                flags |= NodeFlags::ACCESS_DENIED;
            }
            TempNode::folder(name, modified_ts, flags, children)
        })
        .collect();

    files.extend(scanned);
    (files, incomplete)
}

/// Name, path, time, flags and `(dev, ino)` of a folder still to walk.
type PendingDirectory = (OsString, PathBuf, i64, NodeFlags, (u64, u64));

/// The node for a file, counted in the scan totals; a hard link to a file already counted
/// adds no size.
fn file_node<F>(
    name: std::ffi::OsString,
    meta: &std::fs::Metadata,
    modified_ts: i64,
    flags: NodeFlags,
    context: &WalkContext<'_, F>,
) -> TempNode {
    let (link, counted) = record_hard_link(meta, context);
    let (logical, allocated) = if counted {
        (0, 0)
    } else {
        (meta.len(), allocated_file_size(meta, flags))
    };
    context.counters.files.fetch_add(1, Ordering::Relaxed);
    context.counters.bytes.fetch_add(logical, Ordering::Relaxed);
    TempNode {
        name,
        modified_ts,
        flags,
        contents: TempContents::File {
            logical,
            allocated,
            link,
        },
    }
}

/// The files and the folders still to walk in one listing, and whether part of it could not
/// be read (an entry or its metadata failed for another reason than being removed meanwhile).
fn collect_directory_entries<F>(
    entries: std::fs::ReadDir,
    dir_dev: u64,
    context: &WalkContext<'_, F>,
) -> (Vec<TempNode>, Vec<PendingDirectory>, bool) {
    let mut files = Vec::new();
    let mut subdirs = Vec::new();
    let mut incomplete = false;

    for entry in entries {
        if context.cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(entry) = entry else {
            incomplete = true;
            continue;
        };
        let child_path = entry.path();
        let meta = match read_scannable_metadata(&entry, &child_path, dir_dev, context) {
            Ok(Some(meta)) => meta,
            Ok(None) => continue,
            Err(_) => {
                incomplete = true;
                continue;
            }
        };

        match classify_entry(entry.file_name(), child_path, &meta, context) {
            ListedEntry::Node(node) => files.push(node),
            ListedEntry::Dir(dir) => subdirs.push(dir),
        }
    }
    (files, subdirs, incomplete)
}

/// A listed entry: a file or folder symlink counted as it is, or a folder still to walk.
enum ListedEntry {
    Node(TempNode),
    Dir(PendingDirectory),
}

/// Counts the entry `name` at `child_path` and sorts it: a file or a symlink to a folder is a
/// finished node, a folder is walked later.
fn classify_entry<F>(
    name: OsString,
    child_path: PathBuf,
    meta: &std::fs::Metadata,
    context: &WalkContext<'_, F>,
) -> ListedEntry {
    let modified_ts = modified_secs(meta);
    let mut flags = entry_flags(&name, meta);
    if !meta.is_dir() {
        return ListedEntry::Node(file_node(name, meta, modified_ts, flags, context));
    }
    flags |= NodeFlags::DIR;
    context.counters.dirs.fetch_add(1, Ordering::Relaxed);
    if flags.contains(NodeFlags::SYMLINK) {
        ListedEntry::Node(TempNode::folder(name, modified_ts, flags, Vec::new()))
    } else {
        use std::os::unix::fs::MetadataExt;
        ListedEntry::Dir((
            name,
            child_path,
            modified_ts,
            flags,
            (meta.dev(), meta.ino()),
        ))
    }
}

/// The metadata of an entry, in a folder on device `dir_dev`, that the scan counts; `None`
/// for one it leaves out (pseudo folders, another filesystem, an entry removed since the
/// listing).
fn read_scannable_metadata<F>(
    entry: &std::fs::DirEntry,
    path: &Path,
    dir_dev: u64,
    context: &WalkContext<'_, F>,
) -> std::io::Result<Option<std::fs::Metadata>> {
    use std::os::unix::fs::MetadataExt;
    if is_linux_virtual_pseudo_dir(path) {
        return Ok(None);
    }
    // A file's full path can exceed PATH_MAX even when its parent opened successfully.
    let metadata = match entry.metadata() {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    // Only a change of device can be a mount point, so most entries skip the lookup.
    if metadata.dev() != dir_dev && context.other_mounts.contains(path) {
        return Ok(None);
    }
    Ok(Some(metadata))
}

/// Whether the folder `dir` (`(dev, ino)`) is walked for the first time (see `seen_dirs`).
fn is_first_walk<F>(dir: (u64, u64), context: &WalkContext<'_, F>) -> bool {
    context
        .seen_dirs
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(dir)
}

/// The scan slot for this link, and whether another path already counted its bytes.
fn record_hard_link<F>(
    meta: &std::fs::Metadata,
    context: &WalkContext<'_, F>,
) -> (Option<usize>, bool) {
    use std::os::unix::fs::MetadataExt;
    if meta.nlink() < 2 {
        return (None, false);
    }
    let mut links = context
        .hard_links
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (slot, counted) = links.record((meta.dev(), meta.ino()));
    (Some(slot), counted)
}

fn entry_flags(name: &OsStr, metadata: &std::fs::Metadata) -> NodeFlags {
    let mut flags = NodeFlags::empty();
    if name.as_encoded_bytes().starts_with(b".") {
        flags |= NodeFlags::HIDDEN;
    }
    if metadata.file_type().is_symlink() {
        flags |= NodeFlags::SYMLINK;
    }
    flags
}

/// Bytes the file occupies on disk (`st_blocks` × 512); symlinks count as zero.
fn allocated_file_size(meta: &std::fs::Metadata, flags: NodeFlags) -> u64 {
    use std::os::unix::fs::MetadataExt;
    if flags.contains(NodeFlags::SYMLINK) {
        return 0;
    }
    meta.blocks().saturating_mul(512)
}
