//! Shared parallel directory traversal, counters, and tree construction.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, TryLockError};
use std::time::Instant;

use super::{DiskScanEvent, DiskScanProgress, folder_display_name, scan_io_pool};
use crate::tree::{DiskTree, NodeFlags, NodeId, ScanScope, modified_secs};

mod mounts;
mod unix;
use unix::{WalkContext, walk_dir_recursive};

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
        self.report(now_ms, on_event, path_hint);
    }

    /// Sends the counts now, with `path_hint` as the current path when it can be set.
    fn report<F>(&self, now_ms: u64, on_event: &F, path_hint: Option<&Path>)
    where
        F: Fn(DiskScanEvent),
    {
        // A poisoned lock still holds a whole path (each update is one assignment), so it is
        // used as it is.
        if let Some(p) = path_hint {
            let guard = match self.current_path.try_lock() {
                Ok(guard) => Some(guard),
                Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
                // Another thread is writing its own path, which shows instead.
                Err(TryLockError::WouldBlock) => None,
            };
            if let Some(mut guard) = guard {
                *guard = p.to_string_lossy().into_owned();
            }
        }
        let cur = self
            .current_path
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        on_event(DiskScanEvent::Progress(DiskScanProgress {
            files_scanned: self.files.load(Ordering::Relaxed),
            dirs_scanned: self.dirs.load(Ordering::Relaxed),
            bytes_scanned: self.bytes.load(Ordering::Relaxed),
            denied_count: self.denied.load(Ordering::Relaxed),
            current_path: cur,
            elapsed_ms: now_ms,
        }));
    }
}

/// The parallel walk sees links in a different order from the final node arena.
/// Give only multiply-linked files a slot, in the order the scanner counted them.
#[derive(Default)]
struct HardLinks {
    last: HashMap<(u64, u64), usize>,
    previous: Vec<Option<usize>>,
}

impl HardLinks {
    fn record(&mut self, inode: (u64, u64)) -> (usize, bool) {
        let slot = self.previous.len();
        let previous = self.last.insert(inode, slot);
        self.previous.push(previous);
        (slot, previous.is_some())
    }
}

struct TempNode {
    name: OsString,
    modified_ts: i64,
    flags: NodeFlags,
    contents: TempContents,
}

enum TempContents {
    Folder(Vec<TempNode>),
    File {
        logical: u64,
        allocated: u64,
        link: Option<usize>,
    },
}

impl TempNode {
    /// A folder (or a link to one, with no `children`); its sizes are summed from its files.
    fn folder(name: OsString, modified_ts: i64, flags: NodeFlags, children: Vec<TempNode>) -> Self {
        TempNode {
            name,
            modified_ts,
            flags,
            contents: TempContents::Folder(children),
        }
    }
}

/// Scans `root_path`; with `one_filesystem`, folders on other filesystems mounted below it
/// are left out (a volume scan; "All Drives" scans each of them as its own volume).
pub(super) fn scan_directory_parallel<F>(
    root_path: &Path,
    one_filesystem: bool,
    cancel: &Arc<AtomicBool>,
    started: Instant,
    on_event: &Arc<F>,
) -> Result<DiskTree, String>
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    let counters = Arc::new(WalkCounters::new(root_path.to_string_lossy().into_owned()));

    on_event(DiskScanEvent::Progress(DiskScanProgress {
        files_scanned: 0,
        dirs_scanned: 0,
        bytes_scanned: 0,
        denied_count: 0,
        current_path: root_path.to_string_lossy().into_owned(),
        elapsed_ms: started.elapsed().as_millis() as u64,
    }));

    // A folder that cannot be listed is a failed scan, not an empty one.
    std::fs::read_dir(root_path)
        .map_err(|err| format!("Cannot read {}: {err}", root_path.display()))?;
    let root_meta = std::fs::metadata(root_path)
        .map_err(|err| format!("Cannot read {}: {err}", root_path.display()))?;
    let root_modified = modified_secs(&root_meta);
    let root_dir = {
        use std::os::unix::fs::MetadataExt;
        (root_meta.dev(), root_meta.ino())
    };
    let other_mounts = if one_filesystem {
        mounts::read_other_filesystem_mounts(root_path)?
    } else {
        Default::default()
    };
    // Resolved once here, in the scan, so `covers_change` needs no filesystem access and a
    // folder opened through a link still covers the real paths the Trash restores to.
    let real_root = std::fs::canonicalize(root_path)
        .map_err(|err| format!("Cannot resolve {}: {err}", root_path.display()))?;
    let ((root_children, root_incomplete), excluded_mounts, previous) =
        scan_io_pool().install(|| {
            let context = WalkContext {
                other_mounts,
                cancel,
                counters: &counters,
                started,
                on_event,
                hard_links: Mutex::default(),
                seen_dirs: Mutex::default(),
            };
            let entries = walk_dir_recursive(root_path, root_dir, &context, 0);
            let links = context
                .hard_links
                .into_inner()
                .unwrap_or_else(PoisonError::into_inner);
            (entries, context.other_mounts, links.previous)
        });

    if cancel.load(Ordering::Relaxed) {
        return Err("Scan cancelled.".to_string());
    }
    // The last counts, which the throttle may have held back: All Drives adds them up while
    // other drives still scan.
    counters.report(
        started.elapsed().as_millis() as u64,
        on_event.as_ref(),
        None,
    );

    let mut tree = build_walk_tree(
        root_path,
        root_children,
        root_incomplete,
        &counters,
        previous,
    );
    // The root shows its own time too, as every other folder does.
    tree.raise_modified(tree.root, root_modified);
    tree.change_scopes = vec![ScanScope::new(
        root_path.to_path_buf(),
        (real_root != root_path).then_some(real_root),
        excluded_mounts,
    )];
    Ok(tree)
}

/// The tree of `root_children` under `root_path`; `root_incomplete`: some of the root's own
/// entries could not be read, so it shows, and counts, as not fully read.
fn build_walk_tree(
    root_path: &Path,
    root_children: Vec<TempNode>,
    root_incomplete: bool,
    counters: &WalkCounters,
    previous: Vec<Option<usize>>,
) -> DiskTree {
    let root_name = folder_display_name(root_path);
    let mut tree = DiskTree::new_root(root_name, root_path.to_path_buf(), false);
    if root_incomplete {
        tree.nodes[tree.root as usize].flags |= NodeFlags::ACCESS_DENIED;
    }
    let est_total =
        (counters.files.load(Ordering::Relaxed) + counters.dirs.load(Ordering::Relaxed)) as usize;
    tree.reserve_nodes(est_total.min(2_000_000));

    let mut link_ids = vec![0; previous.len()];
    let mut stack = vec![(tree.root, root_children)];
    while let Some((parent, children)) = stack.pop() {
        for temp in children {
            append_node(&mut tree, parent, temp, &mut link_ids, &mut stack);
        }
    }
    for (slot, prior) in previous.into_iter().enumerate() {
        if let Some(prior) = prior {
            tree.next_hard_link.insert(link_ids[prior], link_ids[slot]);
        }
    }

    tree.finalize_rollups();
    tree
}

fn append_node(
    tree: &mut DiskTree,
    parent: NodeId,
    temp: TempNode,
    link_ids: &mut [NodeId],
    stack: &mut Vec<(NodeId, Vec<TempNode>)>,
) {
    let (logical, allocated) = match temp.contents {
        TempContents::File {
            logical, allocated, ..
        } => (logical, allocated),
        TempContents::Folder(_) => (0, 0),
    };
    let name = Arc::from(temp.name.to_string_lossy());
    let raw = temp.name.to_str().is_none().then_some(temp.name);
    let id = tree.add_scanned_node(
        parent,
        (name, raw),
        logical,
        allocated,
        temp.modified_ts,
        temp.flags,
    );
    match temp.contents {
        TempContents::Folder(children) if !children.is_empty() => stack.push((id, children)),
        TempContents::File {
            link: Some(slot), ..
        } => link_ids[slot] = id,
        _ => {}
    }
}
