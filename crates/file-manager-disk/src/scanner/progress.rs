//! Scan progress snapshots and events sent to the UI.

use crate::tree::{DiskTree, ScanEngineKind};
use std::sync::Arc;

/// Live progress snapshot emitted periodically during a disk scan.
#[derive(Debug, Clone)]
pub struct DiskScanProgress {
    pub engine: ScanEngineKind,
    pub files_scanned: u64,
    pub dirs_scanned: u64,
    pub bytes_scanned: u64,
    pub denied_count: u64,
    pub current_path: String,
    pub elapsed_ms: u64,
}

/// Events emitted by a background disk scan job to the UI thread.
#[derive(Debug, Clone)]
pub enum DiskScanEvent {
    Progress(DiskScanProgress),
    Finished {
        tree: Arc<DiskTree>,
        elapsed_ms: u64,
    },
    Cancelled,
    Failed(String),
}
