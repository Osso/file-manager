//! Disk Space Analyzer engine for File Manager.
//!
//! Provides an arena-backed `DiskTree` with instant bottom-up size rollups and soft-delete,
//! a squarified `TreemapLayout` engine, and a parallel directory-walk scanner.

pub mod scanner;
pub mod tree;
pub mod treemap;

pub use scanner::{
    DiskScanEvent, DiskScanProgress, DiskScanTarget, cluster_size_for_path, spawn_disk_scan,
};
pub use tree::{
    DiskSortColumn, DiskSortSpec, DiskTree, ExtInterner, ExtensionStat, FileNode, NodeFlags,
    NodeId, VisibleRow,
};
pub use treemap::{
    TREEMAP_LEGEND_ITEMS, TreemapHeader, TreemapLayout, TreemapRect, color_for_extension,
    color_for_node,
};
