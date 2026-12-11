//! Concurrent volume scans and combined tree aggregation.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use file_manager_core::{DriveKind, VolumeInfo};
use rayon::prelude::*;

use super::walk::scan_directory_parallel;
use super::{DiskScanEvent, DiskScanProgress, scan_io_pool};
use crate::tree::{DiskTree, FileNode, NodeFlags, NodeId};

pub(super) fn scan_all_fixed_drives<F>(
    volumes: &[VolumeInfo],
    cancel: &Arc<AtomicBool>,
    started: Instant,
    on_event: &Arc<F>,
) -> Result<DiskTree, String>
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    let mut targets: Vec<VolumeInfo> = volumes
        .iter()
        .filter(|v| v.kind == DriveKind::Fixed && v.root_path.exists())
        .cloned()
        .collect();
    if targets.is_empty() {
        targets = volumes
            .iter()
            .filter(|v| v.root_path.exists())
            .cloned()
            .collect();
    }
    if targets.is_empty() {
        return Err("No accessible local drives were found.".to_string());
    }

    on_event(DiskScanEvent::Progress(DiskScanProgress {
        files_scanned: 0,
        dirs_scanned: 0,
        bytes_scanned: 0,
        denied_count: 0,
        current_path: format!("Scanning {} drives in parallel...", targets.len()),
        elapsed_ms: started.elapsed().as_millis() as u64,
    }));

    // Scan all fixed physical drives concurrently so multi-drive systems finish in max(drive_time)
    // instead of sum(drive_time).
    let scanned_results: Vec<(String, DiskTree)> = scan_io_pool().install(|| {
        targets
            .par_iter()
            .filter_map(|vol| {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                let label = vol.root_path.to_string_lossy().into_owned();
                let tree = scan_directory_parallel(&vol.root_path, true, cancel, started, on_event)
                    .unwrap_or_else(|err| unreadable_drive(&vol.root_path, &label, &err));
                Some((label, tree))
            })
            .collect()
    });

    if cancel.load(Ordering::Relaxed) {
        return Err("Scan cancelled.".to_string());
    }

    let mut combined = DiskTree::new_root("All Drives", PathBuf::new(), true);

    for (drive_label, sub_tree) in scanned_results {
        let combined_root = combined.root;
        attach_subtree(&mut combined, combined_root, &drive_label, &sub_tree);
    }

    combined.finalize_rollups();
    Ok(combined)
}

/// An empty drive marked as not readable, so a drive that failed still shows in All Drives.
fn unreadable_drive(root: &Path, label: &str, err: &str) -> DiskTree {
    eprintln!("file-manager: disk analyzer: {err}");
    let mut tree = DiskTree::new_root(label, root.to_path_buf(), false);
    let root_id = tree.root;
    if let Some(node) = tree.nodes.get_mut(root_id as usize) {
        node.flags |= NodeFlags::ACCESS_DENIED;
    }
    tree
}

/// Copies the tree `src` into `dst` as a folder `root_name` under `dst_parent`.
fn attach_subtree(dst: &mut DiskTree, dst_parent: NodeId, root_name: &str, src: &DiskTree) {
    let Some(src_root) = src.get(src.root) else {
        return;
    };
    dst.reserve_nodes(src.nodes.len());
    let new_root = dst.add_node(
        dst_parent,
        root_name,
        0,
        0,
        src_root.modified_ts,
        src_root.flags,
    );
    if src.root_path.to_str().is_none() {
        dst.raw_names
            .insert(new_root, src.root_path.clone().into_os_string());
    }

    let mut stack: Vec<(NodeId, NodeId)> = vec![(src.root, new_root)];
    while let Some((src_id, dst_id)) = stack.pop() {
        for child_id in src.children(src_id) {
            let Some(child) = src.get(child_id) else {
                continue;
            };
            let new_child = copy_node(dst, dst_id, src, child_id, child);
            if child.is_dir() {
                stack.push((child_id, new_child));
            }
        }
    }
}

/// Adds node `id` of `src` (`node`) under `dst_parent` in `dst`, with its raw name.
fn copy_node(
    dst: &mut DiskTree,
    dst_parent: NodeId,
    src: &DiskTree,
    id: NodeId,
    node: &FileNode,
) -> NodeId {
    // A folder's sizes are summed again from its files.
    let (logical, allocated) = if node.is_dir() {
        (0, 0)
    } else {
        (node.logical_size, node.allocated_size)
    };
    let name = Arc::clone(&node.name);
    let new_id = dst.add_node(
        dst_parent,
        name,
        logical,
        allocated,
        node.modified_ts,
        node.flags,
    );
    if let Some(raw) = src.raw_names.get(&id) {
        dst.raw_names.insert(new_id, raw.clone());
    }
    new_id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::NodeFlags;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    /// The drive node held only its lossy name, so a file on a drive mounted at a path that is
    /// not UTF-8 got no path (or a wrong one) to open, copy or delete.
    #[test]
    fn a_drive_mounted_at_a_path_that_is_not_utf8_gives_its_real_paths() {
        let mount = PathBuf::from(OsStr::from_bytes(b"/mnt/caf\xe9"));
        let mut drive = DiskTree::new_root("caf", mount.clone(), false);
        drive.add_node(drive.root, "f.txt", 1, 4_096, 0, NodeFlags::empty());
        let mut combined = DiskTree::new_root("All Drives", PathBuf::new(), true);
        let root = combined.root;
        attach_subtree(&mut combined, root, &mount.to_string_lossy(), &drive);

        let file = combined.find_path(&mount.join("f.txt")).expect("listed");
        assert_eq!(combined.full_path(file).unwrap(), mount.join("f.txt"));
    }
}
