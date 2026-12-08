//! NTFS MFT service and raw MFT tree construction.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use file_manager_core::VolumeInfo;
use file_manager_mft::mft_raw::{NTFS_ROOT_RECORD_ID, scan_volume_mft_entries};
use file_manager_mft::{
    ExportedMftNode, FLAG_IS_COMPRESSED, FLAG_IS_DIR, FLAG_IS_HIDDEN, FLAG_IS_SYMLINK,
    FLAG_IS_SYSTEM, export_volume_tree_via_service,
};
use file_manager_platform::is_elevated;

use super::{DiskScanEvent, DiskScanProgress};
use crate::tree::{DiskTree, NodeFlags, NodeId, ScanEngineKind};

/// Attempts fast NTFS MFT scanning: first via `FileManagerIndexService` IPC (zero UAC),
/// then via direct raw `$MFT` reading when running elevated.
pub(super) fn try_fast_mft_volume<F>(
    vol: &VolumeInfo,
    drive_letter: char,
    cancel: &Arc<AtomicBool>,
    started: Instant,
    on_event: &Arc<F>,
) -> Option<DiskTree>
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    let root_name = format!("{}:\\", drive_letter.to_ascii_uppercase());
    if let Ok(tree) = build_tree_from_mft_service(
        &vol.root_path,
        root_name,
        drive_letter,
        None,
        cancel,
        started,
        on_event,
    ) {
        return Some(tree);
    }
    if cancel.load(Ordering::Relaxed) {
        return None;
    }

    if is_elevated() {
        on_event(DiskScanEvent::Progress(DiskScanProgress {
            engine: ScanEngineKind::NtfsMft,
            files_scanned: 0,
            dirs_scanned: 0,
            bytes_scanned: 0,
            denied_count: 0,
            current_path: format!("Reading {drive_letter}:\\ $MFT directly..."),
            elapsed_ms: started.elapsed().as_millis() as u64,
        }));
        if let Ok(entries) = scan_volume_mft_entries(drive_letter, cancel) {
            return Some(build_tree_from_raw_mft(
                &vol.root_path,
                drive_letter,
                entries,
            ));
        }
    }

    None
}

pub(super) fn build_tree_from_mft_service<F>(
    root_path: &Path,
    root_name: String,
    drive_letter: char,
    scope_path: Option<String>,
    cancel: &Arc<AtomicBool>,
    started: Instant,
    on_event: &Arc<F>,
) -> Result<DiskTree, String>
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    let mut tree = DiskTree::new_root(
        root_name,
        root_path.to_path_buf(),
        false,
        ScanEngineKind::MftService,
    );
    let mut stream_to_node: Vec<NodeId> = Vec::with_capacity(65_536);
    let mut files_seen = 0u64;
    let mut dirs_seen = 0u64;
    let mut bytes_seen = 0u64;

    export_volume_tree_via_service(
        drive_letter,
        scope_path,
        cancel,
        |chunk: Vec<ExportedMftNode>| {
            tree.reserve_nodes(chunk.len());
            stream_to_node.reserve(chunk.len());
            for rec in chunk {
                if stream_to_node.is_empty() && rec.parent_idx == u32::MAX {
                    if let Some(root) = tree.get_mut(tree.root) {
                        root.modified_ts = rec.modified_secs;
                    }
                    stream_to_node.push(tree.root);
                    continue;
                }
                let parent_id = stream_to_node
                    .get(rec.parent_idx as usize)
                    .copied()
                    .unwrap_or(tree.root);
                let flags = mft_flags_to_node_flags(rec.flags);
                if flags.contains(NodeFlags::DIR) {
                    dirs_seen += 1;
                } else {
                    files_seen += 1;
                    bytes_seen = bytes_seen.saturating_add(rec.logical_size);
                }
                let nid = tree.add_node(
                    parent_id,
                    rec.name,
                    rec.logical_size,
                    rec.allocated_size,
                    rec.modified_secs,
                    flags,
                );
                stream_to_node.push(nid);
            }

            on_event(DiskScanEvent::Progress(DiskScanProgress {
                engine: ScanEngineKind::MftService,
                files_scanned: files_seen,
                dirs_scanned: dirs_seen,
                bytes_scanned: bytes_seen,
                denied_count: 0,
                current_path: format!(
                    "Streaming {} ({} items)...",
                    root_path.display(),
                    files_seen + dirs_seen
                ),
                elapsed_ms: started.elapsed().as_millis() as u64,
            }));
        },
    )?;

    if stream_to_node.is_empty() {
        return Err("MFT service returned an empty tree.".to_string());
    }

    tree.finalize_rollups();
    Ok(tree)
}

pub(super) fn build_tree_from_raw_mft(
    root_path: &Path,
    drive_letter: char,
    entries: Vec<file_manager_mft::mft_raw::MergedMftEntry>,
) -> DiskTree {
    let root_name = format!("{}:\\", drive_letter.to_ascii_uppercase());
    let mut tree = DiskTree::new_root(
        root_name,
        root_path.to_path_buf(),
        false,
        ScanEngineKind::NtfsMft,
    );
    tree.reserve_nodes(entries.len());

    let mut children: HashMap<u64, Vec<usize>> = HashMap::with_capacity(entries.len() / 8);
    for (idx, e) in entries.iter().enumerate() {
        if e.file_ref == NTFS_ROOT_RECORD_ID {
            if let Some(root) = tree.get_mut(tree.root) {
                root.modified_ts = e.modified_secs;
            }
            continue;
        }
        if e.name.is_empty() || e.parent_ref == e.file_ref {
            continue;
        }
        children.entry(e.parent_ref).or_default().push(idx);
    }

    let mut stack: Vec<(u64, NodeId, u16)> = vec![(NTFS_ROOT_RECORD_ID, tree.root, 0)];
    let mut visited: HashMap<u64, ()> = HashMap::with_capacity(entries.len());
    visited.insert(NTFS_ROOT_RECORD_ID, ());

    while let Some((dir_ref, parent_id, depth)) = stack.pop() {
        if depth >= 128 {
            continue;
        }
        let Some(kids) = children.get(&dir_ref) else {
            continue;
        };
        for &entry_idx in kids {
            let e = &entries[entry_idx];
            if visited.insert(e.file_ref, ()).is_some() {
                continue;
            }
            let flags = mft_flags_to_node_flags(e.flags);
            let is_dir = flags.contains(NodeFlags::DIR);
            let is_sym = flags.intersects(NodeFlags::SYMLINK | NodeFlags::REPARSE);
            let (logical, allocated) = if is_dir || is_sym || e.size == 0 {
                (0, 0)
            } else {
                (e.size, e.allocated_size)
            };
            let nid = tree.add_node(
                parent_id,
                e.name.as_str(),
                logical,
                allocated,
                e.modified_secs,
                flags,
            );
            if is_dir && !is_sym {
                stack.push((e.file_ref, nid, depth + 1));
            }
        }
    }

    tree.finalize_rollups();
    tree
}

fn mft_flags_to_node_flags(raw: u16) -> NodeFlags {
    let mut flags = NodeFlags::empty();
    if (raw & FLAG_IS_DIR) != 0 {
        flags |= NodeFlags::DIR;
    }
    if (raw & FLAG_IS_HIDDEN) != 0 {
        flags |= NodeFlags::HIDDEN;
    }
    if (raw & FLAG_IS_SYSTEM) != 0 {
        flags |= NodeFlags::SYSTEM;
    }
    if (raw & FLAG_IS_SYMLINK) != 0 {
        flags |= NodeFlags::SYMLINK | NodeFlags::REPARSE;
    }
    if (raw & FLAG_IS_COMPRESSED) != 0 {
        flags |= NodeFlags::COMPRESSED;
    }
    flags
}
