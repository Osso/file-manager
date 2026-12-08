//! Shared parallel directory traversal, counters, and tree construction.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::{
    DiskScanEvent, DiskScanProgress, cluster_size_for_path, folder_display_name, scan_io_pool,
};
use crate::tree::{DiskTree, NodeFlags, NodeId, ScanEngineKind};

#[cfg(not(target_os = "windows"))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(not(target_os = "windows"))]
use unix::{WalkContext, walk_dir_recursive};
#[cfg(target_os = "windows")]
use windows::walk_dir_recursive;

struct WalkCounters {
    files: AtomicU64,
    dirs: AtomicU64,
    bytes: AtomicU64,
    denied: AtomicU64,
    last_emit_ms: AtomicU64,
    current_path: Mutex<String>,
}

impl WalkCounters {
    fn new(initial_path: String) -> Self {
        Self {
            files: AtomicU64::new(0),
            dirs: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            denied: AtomicU64::new(0),
            last_emit_ms: AtomicU64::new(0),
            current_path: Mutex::new(initial_path),
        }
    }

    fn maybe_report<F>(&self, started: Instant, on_event: &F, path_hint: Option<&Path>)
    where
        F: Fn(DiskScanEvent),
    {
        let now_ms = started.elapsed().as_millis() as u64;
        let prev = self.last_emit_ms.load(Ordering::Relaxed);
        if now_ms.saturating_sub(prev) < 60 {
            return;
        }
        if self
            .last_emit_ms
            .compare_exchange(prev, now_ms, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        if let Some(p) = path_hint
            && let Ok(mut guard) = self.current_path.try_lock()
        {
            *guard = p.to_string_lossy().into_owned();
        }
        let cur = self
            .current_path
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        on_event(DiskScanEvent::Progress(DiskScanProgress {
            engine: ScanEngineKind::ParallelWalk,
            files_scanned: self.files.load(Ordering::Relaxed),
            dirs_scanned: self.dirs.load(Ordering::Relaxed),
            bytes_scanned: self.bytes.load(Ordering::Relaxed),
            denied_count: self.denied.load(Ordering::Relaxed),
            current_path: cur,
            elapsed_ms: now_ms,
        }));
    }
}

struct TempNode {
    name: String,
    logical_size: u64,
    allocated_size: u64,
    modified_ts: i64,
    flags: NodeFlags,
    children: Vec<TempNode>,
}

pub(super) fn scan_directory_parallel<F>(
    root_path: &Path,
    cancel: &Arc<AtomicBool>,
    started: Instant,
    on_event: &Arc<F>,
) -> Result<DiskTree, String>
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    let cluster_size = cluster_size_for_path(root_path);
    let counters = Arc::new(WalkCounters::new(root_path.to_string_lossy().into_owned()));

    on_event(DiskScanEvent::Progress(DiskScanProgress {
        engine: ScanEngineKind::ParallelWalk,
        files_scanned: 0,
        dirs_scanned: 0,
        bytes_scanned: 0,
        denied_count: 0,
        current_path: root_path.to_string_lossy().into_owned(),
        elapsed_ms: started.elapsed().as_millis() as u64,
    }));

    let (root_children, _) = scan_io_pool().install(|| {
        #[cfg(target_os = "windows")]
        {
            walk_dir_recursive(
                root_path,
                cluster_size,
                cancel,
                &counters,
                started,
                on_event,
                0,
            )
        }
        #[cfg(not(target_os = "windows"))]
        {
            #[cfg(target_os = "linux")]
            let stay_on_dev = {
                use std::os::unix::fs::MetadataExt;
                if root_path == Path::new("/") {
                    std::fs::symlink_metadata(root_path).ok().map(|m| m.dev())
                } else {
                    None
                }
            };
            let context = WalkContext {
                cluster_size,
                #[cfg(target_os = "linux")]
                stay_on_dev,
                cancel,
                counters: &counters,
                started,
                on_event,
            };
            walk_dir_recursive(root_path, &context, 0)
        }
    });

    if cancel.load(Ordering::Relaxed) {
        return Err("Scan cancelled.".to_string());
    }

    Ok(build_walk_tree(root_path, root_children, &counters))
}

fn build_walk_tree(
    root_path: &Path,
    root_children: Vec<TempNode>,
    counters: &WalkCounters,
) -> DiskTree {
    let root_name = folder_display_name(root_path);
    let mut tree = DiskTree::new_root(
        root_name,
        root_path.to_path_buf(),
        false,
        ScanEngineKind::ParallelWalk,
    );
    let est_total =
        (counters.files.load(Ordering::Relaxed) + counters.dirs.load(Ordering::Relaxed)) as usize;
    tree.reserve_nodes(est_total.min(2_000_000));

    let mut stack: Vec<(NodeId, Vec<TempNode>)> = vec![(tree.root, root_children)];
    while let Some((parent_id, children)) = stack.pop() {
        for temp in children {
            let is_dir = temp.flags.contains(NodeFlags::DIR);
            let nid = tree.add_node(
                parent_id,
                temp.name,
                if is_dir { 0 } else { temp.logical_size },
                if is_dir { 0 } else { temp.allocated_size },
                temp.modified_ts,
                temp.flags,
            );
            if !temp.children.is_empty() {
                stack.push((nid, temp.children));
            }
        }
    }

    tree.finalize_rollups();
    tree
}

#[cfg(not(target_os = "linux"))]
#[inline]
fn round_up_cluster(size: u64, cluster: u64) -> u64 {
    if size == 0 {
        return 0;
    }
    let c = cluster.max(512);
    let rem = size % c;
    if rem == 0 {
        size
    } else {
        size.saturating_add(c - rem)
    }
}
