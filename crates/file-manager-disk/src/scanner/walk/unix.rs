//! Non-Windows directory traversal and Linux filesystem accounting.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

#[cfg(not(target_os = "linux"))]
use super::round_up_cluster;
use super::{DiskScanEvent, TempNode, WalkCounters};
use crate::tree::NodeFlags;
use rayon::prelude::*;

#[cfg(not(target_os = "windows"))]
fn is_linux_virtual_pseudo_dir(path: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        matches!(path.to_str(), Some("/proc" | "/sys" | "/dev" | "/run"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        false
    }
}

pub(super) struct WalkContext<'a, F> {
    pub(super) cluster_size: u64,
    #[cfg(target_os = "linux")]
    pub(super) stay_on_dev: Option<u64>,
    pub(super) cancel: &'a Arc<AtomicBool>,
    pub(super) counters: &'a Arc<WalkCounters>,
    pub(super) started: Instant,
    pub(super) on_event: &'a Arc<F>,
}

#[cfg(not(target_os = "windows"))]
pub(super) fn walk_dir_recursive<F>(
    dir_path: &Path,
    context: &WalkContext<'_, F>,
    depth: u16,
) -> (Vec<TempNode>, bool)
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    if context.cancel.load(Ordering::Relaxed) || depth > 128 {
        return (Vec::new(), false);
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

type PendingDirectory = (String, PathBuf, i64, NodeFlags);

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
        let name = entry.file_name().to_string_lossy().into_owned();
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
            let sz = meta.len();
            let allocated_size = allocated_file_size(&meta, context.cluster_size, &mut flags);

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
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        if let Some(root_dev) = context.stay_on_dev
            && metadata.dev() != root_dev
        {
            return None;
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = context;
    Some(metadata)
}

fn entry_flags(name: &str, metadata: &std::fs::Metadata) -> NodeFlags {
    let mut flags = NodeFlags::empty();
    if name.starts_with('.') {
        flags |= NodeFlags::HIDDEN;
    }
    if metadata.file_type().is_symlink() {
        flags |= NodeFlags::SYMLINK;
    }
    flags
}

fn allocated_file_size(meta: &std::fs::Metadata, cluster_size: u64, flags: &mut NodeFlags) -> u64 {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = cluster_size;
        if flags.contains(NodeFlags::SYMLINK) {
            return 0;
        }
        let physical_size = meta.blocks().saturating_mul(512);
        let logical_size = meta.len();
        if physical_size < logical_size && logical_size > 0 {
            *flags |= NodeFlags::SPARSE;
        }
        physical_size
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = flags;
        round_up_cluster(meta.len(), cluster_size)
    }
}
