//! Concurrent volume scans and combined tree aggregation.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use file_manager_core::{DriveKind, VolumeInfo};
use rayon::prelude::*;

use super::{DiskScanEvent, DiskScanProgress, scan_io_pool, scan_single_volume};
use crate::tree::{DiskTree, NodeId, ScanEngineKind};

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
        engine: ScanEngineKind::Hybrid,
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
                let tree = scan_single_volume(vol, cancel, started, on_event).ok()?;
                let label = vol.root_path.to_string_lossy().into_owned();
                Some((label, tree))
            })
            .collect()
    });

    if cancel.load(Ordering::Relaxed) {
        return Err("Scan cancelled.".to_string());
    }

    let mut combined = DiskTree::new_root(
        "This PC",
        PathBuf::new(),
        true,
        ScanEngineKind::ParallelWalk,
    );
    let mut saw_mft = false;
    let mut saw_walk = false;

    for (drive_label, sub_tree) in scanned_results {
        match sub_tree.engine {
            ScanEngineKind::MftService | ScanEngineKind::NtfsMft => saw_mft = true,
            ScanEngineKind::ParallelWalk => saw_walk = true,
            ScanEngineKind::Hybrid => {
                saw_mft = true;
                saw_walk = true;
            }
        }
        let combined_root = combined.root;
        attach_subtree(&mut combined, combined_root, &drive_label, &sub_tree);
    }

    combined.engine = match (saw_mft, saw_walk) {
        (true, true) => ScanEngineKind::Hybrid,
        (true, false) => ScanEngineKind::MftService,
        _ => ScanEngineKind::ParallelWalk,
    };
    combined.finalize_rollups();
    Ok(combined)
}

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

    let mut stack: Vec<(NodeId, NodeId)> = vec![(src.root, new_root)];
    while let Some((src_id, dst_id)) = stack.pop() {
        for child_id in src.children(src_id) {
            let Some(child) = src.get(child_id) else {
                continue;
            };
            let new_child = dst.add_node(
                dst_id,
                Arc::clone(&child.name),
                if child.is_dir() {
                    0
                } else {
                    child.logical_size
                },
                if child.is_dir() {
                    0
                } else {
                    child.allocated_size
                },
                child.modified_ts,
                child.flags,
            );
            if child.is_dir() {
                stack.push((child_id, new_child));
            }
        }
    }
}
