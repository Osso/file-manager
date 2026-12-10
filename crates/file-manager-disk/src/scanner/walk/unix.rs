//! Directory traversal and Linux filesystem accounting.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::{DiskScanEvent, TempNode, WalkCounters};
use crate::tree::NodeFlags;
use rayon::prelude::*;

fn is_linux_virtual_pseudo_dir(path: &Path) -> bool {
    matches!(path.to_str(), Some("/proc" | "/sys" | "/dev" | "/run"))
}

pub(super) struct WalkContext<'a, F> {
    pub(super) stay_on_dev: Option<u64>,
    pub(super) cancel: &'a Arc<AtomicBool>,
    pub(super) counters: &'a Arc<WalkCounters>,
    pub(super) started: Instant,
    pub(super) on_event: &'a Arc<F>,
    /// `(dev, ino)` of every multiply-linked file already counted, so a hard link adds its
    /// size once (on the first path the walk reaches), like `du`.
    pub(super) counted_hard_links: Mutex<HashSet<(u64, u64)>>,
}

pub(super) fn walk_dir_recursive<F>(
    dir_path: &Path,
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

    let entries = match std::fs::read_dir(dir_path) {
        Ok(rd) => rd,
        Err(err) => {
            let denied = err.kind() == std::io::ErrorKind::PermissionDenied;
            if denied {
                context.counters.denied.fetch_add(1, Ordering::Relaxed);
            }
            return (Vec::new(), denied);
        }
    };

    let (mut files, subdirs) = collect_directory_entries(entries, context);

    context
        .counters
        .maybe_report(context.started, context.on_event.as_ref(), Some(dir_path));

    let scanned: Vec<TempNode> = subdirs
        .into_par_iter()
        .map(|(name, child_path, modified_ts, mut flags)| {
            let (children, denied) = walk_dir_recursive(&child_path, context, depth + 1);
            if denied {
                flags |= NodeFlags::ACCESS_DENIED;
            }
            TempNode {
                name,
                logical_size: 0,
                allocated_size: 0,
                modified_ts,
                flags,
                children,
            }
        })
        .collect();

    files.extend(scanned);
    (files, false)
}

type PendingDirectory = (OsString, PathBuf, i64, NodeFlags);

fn collect_directory_entries<F>(
    entries: std::fs::ReadDir,
    context: &WalkContext<'_, F>,
) -> (Vec<TempNode>, Vec<PendingDirectory>) {
    use std::time::UNIX_EPOCH;

    let mut files = Vec::new();
    let mut subdirs = Vec::new();

    for entry in entries.flatten() {
        if context.cancel.load(Ordering::Relaxed) {
            break;
        }
        let name = entry.file_name();
        let child_path = entry.path();
        let Some(meta) = read_scannable_metadata(&child_path, context) else {
            continue;
        };

        let modified_ts = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut flags = entry_flags(&name, &meta);
        if meta.is_dir() {
            flags |= NodeFlags::DIR;
            context.counters.dirs.fetch_add(1, Ordering::Relaxed);
            if flags.contains(NodeFlags::SYMLINK) {
                files.push(TempNode {
                    name,
                    logical_size: 0,
                    allocated_size: 0,
                    modified_ts,
                    flags,
                    children: Vec::new(),
                });
            } else {
                subdirs.push((name, child_path, modified_ts, flags));
            }
        } else {
            let (sz, allocated_size) = if is_counted_hard_link(&meta, context) {
                (0, 0)
            } else {
                (meta.len(), allocated_file_size(&meta, flags))
            };

            context.counters.files.fetch_add(1, Ordering::Relaxed);
            context.counters.bytes.fetch_add(sz, Ordering::Relaxed);
            files.push(TempNode {
                name,
                logical_size: sz,
                allocated_size,
                modified_ts,
                flags,
                children: Vec::new(),
            });
        }
    }
    (files, subdirs)
}

fn read_scannable_metadata<F>(
    path: &Path,
    context: &WalkContext<'_, F>,
) -> Option<std::fs::Metadata> {
    if is_linux_virtual_pseudo_dir(path) {
        return None;
    }
    let metadata = std::fs::symlink_metadata(path).ok()?;
    use std::os::unix::fs::MetadataExt;
    if let Some(root_dev) = context.stay_on_dev
        && metadata.dev() != root_dev
    {
        return None;
    }
    Some(metadata)
}

/// True for a further path to a hard-linked file whose size an earlier path already counted.
fn is_counted_hard_link<F>(meta: &std::fs::Metadata, context: &WalkContext<'_, F>) -> bool {
    use std::os::unix::fs::MetadataExt;
    if meta.nlink() < 2 {
        return false;
    }
    let mut counted = context
        .counted_hard_links
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    !counted.insert((meta.dev(), meta.ino()))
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
