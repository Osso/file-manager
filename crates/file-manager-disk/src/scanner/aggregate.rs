//! Concurrent volume scans and combined tree aggregation.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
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
    let drive_counts = Arc::new(Mutex::new(vec![[0u64; 4]; targets.len()]));
    let scanned_results: Vec<(String, DiskTree)> = scan_io_pool().install(|| {
        targets
            .par_iter()
            .enumerate()
            .filter_map(|(ix, vol)| {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                let label = vol.root_path.to_string_lossy().into_owned();
                let on_drive_event = Arc::new(summing_progress(ix, &drive_counts, on_event));
                let tree =
                    scan_directory_parallel(&vol.root_path, true, cancel, started, &on_drive_event)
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

/// Passes on the events of drive `ix` with the counts of every drive summed: each drive
/// reports only its own, so the readout jumped between drives. `counts` holds the last files,
/// folders, bytes and unreadable counts of each drive.
fn summing_progress<F>(
    ix: usize,
    counts: &Arc<Mutex<Vec<[u64; 4]>>>,
    on_event: &Arc<F>,
) -> impl Fn(DiskScanEvent) + Send + Sync + 'static
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    let (counts, on_event) = (Arc::clone(counts), Arc::clone(on_event));
    move |event| {
        let DiskScanEvent::Progress(mut progress) = event else {
            on_event(event);
            return;
        };
        // Sent under the lock, so sums reach the UI in the order they were made.
        let mut counts = counts.lock().unwrap_or_else(PoisonError::into_inner);
        counts[ix] = [
            progress.files_scanned,
            progress.dirs_scanned,
            progress.bytes_scanned,
            progress.denied_count,
        ];
        [
            progress.files_scanned,
            progress.dirs_scanned,
            progress.bytes_scanned,
            progress.denied_count,
        ] = counts.iter().fold([0u64; 4], |sum, drive| {
            std::array::from_fn(|i| sum[i] + drive[i])
        });
        on_event(DiskScanEvent::Progress(progress));
    }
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
    // The combined tree covers changes under each drive it was scanned from.
    dst.change_scopes.extend(src.change_scopes.iter().cloned());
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

    // Remap this drive's hard-link edges onto the combined ids. Only linked ids are
    // tracked, so an unlinked drive costs no extra memory.
    let mut linked_ids: HashSet<NodeId> = HashSet::new();
    linked_ids.extend(src.next_hard_link.keys().copied());
    linked_ids.extend(src.next_hard_link.values().copied());
    let mut id_map: HashMap<NodeId, NodeId> = HashMap::with_capacity(linked_ids.len());
    if linked_ids.contains(&src.root) {
        id_map.insert(src.root, new_root);
    }

    let mut stack: Vec<(NodeId, NodeId)> = vec![(src.root, new_root)];
    while let Some((src_id, dst_id)) = stack.pop() {
        for child_id in src.children(src_id) {
            let Some(child) = src.get(child_id) else {
                continue;
            };
            let new_child = copy_node(dst, dst_id, src, child_id, child);
            if linked_ids.contains(&child_id) {
                id_map.insert(child_id, new_child);
            }
            if child.is_dir() {
                stack.push((child_id, new_child));
            }
        }
    }

    for (src_from, src_to) in &src.next_hard_link {
        if let (Some(&dst_from), Some(&dst_to)) = (id_map.get(src_from), id_map.get(src_to)) {
            dst.next_hard_link.insert(dst_from, dst_to);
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
    use crate::tree::ScanScope;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    /// The combined tree took each drive's names but not its scan, so a change on a drive
    /// mounted below another was matched against the wrong root.
    #[test]
    fn all_drives_covers_changes_on_each_scanned_drive() {
        let mut root_drive = DiskTree::new_root("/", PathBuf::from("/"), false);
        root_drive.change_scopes = vec![ScanScope::new(
            PathBuf::from("/"),
            None,
            [PathBuf::from("/home")].into(),
        )];
        let mut home_drive = DiskTree::new_root("/home", PathBuf::from("/home"), false);
        home_drive.change_scopes = vec![ScanScope::new(
            PathBuf::from("/home"),
            None,
            std::collections::HashSet::from([PathBuf::from("/home/osso/My Mount")]),
        )];

        let mut combined = DiskTree::new_root("All Drives", PathBuf::new(), true);
        let root = combined.root;
        attach_subtree(&mut combined, root, "/", &root_drive);
        attach_subtree(&mut combined, root, "/home", &home_drive);

        assert!(combined.covers_change(Path::new("/etc/hosts")));
        assert!(combined.covers_change(Path::new("/home/restored.txt")));
        // Neither drive walked this nested mount.
        assert!(!combined.covers_change(Path::new("/home/osso/My Mount/file.bin")));
    }

    /// Each drive reported only its own counts, so the All Drives readout jumped between drives.
    #[test]
    fn all_drives_progress_adds_up_every_drive() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let seen = Arc::clone(&seen);
            Arc::new(move |event| {
                if let DiskScanEvent::Progress(p) = event {
                    seen.lock()
                        .unwrap()
                        .push((p.files_scanned, p.bytes_scanned, p.current_path));
                }
            })
        };
        let counts = Arc::new(Mutex::new(vec![[0u64; 4]; 2]));
        let progress = |files, bytes, path: &str| {
            DiskScanEvent::Progress(DiskScanProgress {
                files_scanned: files,
                dirs_scanned: 0,
                bytes_scanned: bytes,
                denied_count: 0,
                current_path: path.to_string(),
                elapsed_ms: 0,
            })
        };
        let (first, second) = (
            summing_progress(0, &counts, &sink),
            summing_progress(1, &counts, &sink),
        );
        first(progress(10, 1000, "/a"));
        second(progress(3, 50, "/b"));
        first(progress(12, 1200, "/a/x"));
        assert_eq!(
            *seen.lock().unwrap(),
            [
                (10, 1000, "/a".into()),
                (13, 1050, "/b".into()),
                (15, 1250, "/a/x".into())
            ]
        );
    }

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

    /// Deleting the counted hard-link owner in the combined tree moves its sizes to the
    /// surviving link, so the root totals keep the bytes. The second drive shares local
    /// node ids with the first: its ids must not be mistaken for the first drive's links.
    #[test]
    fn deleting_a_hard_link_owner_after_aggregation_keeps_the_survivors_sizes() {
        const SIZE: u64 = 32 * 1024;
        let mut drive_a = DiskTree::new_root("/a", PathBuf::from("/a"), false);
        let dir1 = drive_a.add_node(drive_a.root, "d1", 0, 0, 0, NodeFlags::DIR);
        let owner_src = drive_a.add_node(dir1, "owner", SIZE, SIZE, 0, NodeFlags::empty());
        let dir2 = drive_a.add_node(drive_a.root, "d2", 0, 0, 0, NodeFlags::DIR);
        let survivor_src = drive_a.add_node(dir2, "survivor", 0, 0, 0, NodeFlags::empty());
        drive_a.next_hard_link.insert(owner_src, survivor_src);

        let mut drive_b = DiskTree::new_root("/b", PathBuf::from("/b"), false);
        drive_b.add_node(drive_b.root, "other", 4_096, 4_096, 0, NodeFlags::empty());

        let mut combined = DiskTree::new_root("All Drives", PathBuf::new(), true);
        let root = combined.root;
        attach_subtree(&mut combined, root, "/b", &drive_b);
        attach_subtree(&mut combined, root, "/a", &drive_a);
        combined.finalize_rollups();

        let owner = combined
            .find_path(Path::new("/a/d1/owner"))
            .expect("owner listed");
        let survivor = combined
            .find_path(Path::new("/a/d2/survivor"))
            .expect("survivor listed");
        let other = combined
            .find_path(Path::new("/b/other"))
            .expect("other listed");
        assert_eq!(combined.next_hard_link.get(&owner), Some(&survivor));
        assert_eq!(combined.get(survivor).unwrap().logical_size, 0);
        let root_logical = combined.get(root).unwrap().logical_size;
        let root_allocated = combined.get(root).unwrap().allocated_size;
        assert_eq!(root_logical, SIZE + 4_096);
        assert_eq!(root_allocated, SIZE + 4_096);

        assert!(combined.remove_subtree_soft(owner));

        let survivor_node = combined.get(survivor).unwrap();
        assert_eq!(survivor_node.logical_size, SIZE);
        assert_eq!(survivor_node.allocated_size, SIZE);
        assert_eq!(combined.get(root).unwrap().logical_size, root_logical);
        assert_eq!(combined.get(root).unwrap().allocated_size, root_allocated);
        assert_eq!(combined.get(other).unwrap().logical_size, 4_096);
    }
}
