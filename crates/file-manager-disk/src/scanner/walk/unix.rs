//! Non-Windows directory traversal and Linux filesystem accounting.

use std::path::Path;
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

#[cfg(not(target_os = "windows"))]
#[allow(clippy::too_many_arguments)]
pub(super) fn walk_dir_recursive<F>(
    dir_path: &Path,
    cluster_size: u64,
    stay_on_dev: Option<u64>,
    cancel: &Arc<AtomicBool>,
    counters: &Arc<WalkCounters>,
    started: Instant,
    on_event: &Arc<F>,
    depth: u16,
) -> (Vec<TempNode>, bool)
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    #[cfg(target_os = "linux")]
    use std::os::unix::fs::MetadataExt;
    use std::time::UNIX_EPOCH;

    if cancel.load(Ordering::Relaxed) || depth > 128 {
        return (Vec::new(), false);
    }

    let entries = match std::fs::read_dir(dir_path) {
        Ok(rd) => rd,
        Err(err) => {
            let denied = err.kind() == std::io::ErrorKind::PermissionDenied;
            if denied {
                counters.denied.fetch_add(1, Ordering::Relaxed);
            }
            return (Vec::new(), denied);
        }
    };

    let mut files = Vec::new();
    let mut subdirs = Vec::new();

    for entry in entries.flatten() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let child_path = entry.path();
        if is_linux_virtual_pseudo_dir(&child_path) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&child_path) else {
            continue;
        };
        #[cfg(target_os = "linux")]
        if let Some(root_dev) = stay_on_dev
            && meta.dev() != root_dev
        {
            continue;
        }

        let modified_ts = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut flags = NodeFlags::empty();
        if name.starts_with('.') {
            flags |= NodeFlags::HIDDEN;
        }
        if meta.file_type().is_symlink() {
            flags |= NodeFlags::SYMLINK;
        }
        if meta.is_dir() {
            flags |= NodeFlags::DIR;
            counters.dirs.fetch_add(1, Ordering::Relaxed);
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
            #[cfg(target_os = "linux")]
            let allocated_size = {
                let _ = cluster_size;
                if flags.contains(NodeFlags::SYMLINK) {
                    0
                } else {
                    let phys = meta.blocks().saturating_mul(512);
                    if phys < sz && sz > 0 {
                        flags |= NodeFlags::SPARSE;
                    }
                    phys
                }
            };
            #[cfg(not(target_os = "linux"))]
            let allocated_size = round_up_cluster(sz, cluster_size);

            counters.files.fetch_add(1, Ordering::Relaxed);
            counters.bytes.fetch_add(sz, Ordering::Relaxed);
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

    counters.maybe_report(started, on_event.as_ref(), Some(dir_path));

    let scanned: Vec<TempNode> = subdirs
        .into_par_iter()
        .map(|(name, child_path, modified_ts, mut flags)| {
            let (children, denied) = walk_dir_recursive(
                &child_path,
                cluster_size,
                stay_on_dev,
                cancel,
                counters,
                started,
                on_event,
                depth + 1,
            );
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
