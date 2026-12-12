use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bitflags::bitflags;

/// Compact 32-bit index into `DiskTree::nodes` (supports up to ~4 billion nodes).
pub type NodeId = u32;

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct NodeFlags: u8 {
        const DIR           = 1 << 0;
        const HIDDEN        = 1 << 1;
        const SYMLINK       = 1 << 2;
        const ACCESS_DENIED = 1 << 3;
    }
}

/// Arena-allocated filesystem node with intrusive child/sibling linked list.
#[derive(Debug, Clone)]
pub struct FileNode {
    pub parent: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub next_sibling: Option<NodeId>,
    pub name: Arc<str>,
    /// Interned lowercase extension ID (`0` = no extension / directory).
    pub ext_id: u32,
    /// Logical byte size (for directories: recursive sum of descendant files).
    pub logical_size: u64,
    /// Allocated byte size on disk (for directories: recursive sum of descendant files).
    pub allocated_size: u64,
    /// Last modification timestamp as Unix epoch seconds.
    pub modified_ts: i64,
    /// Recursive descendant file count (0 for files).
    pub file_count: u32,
    /// Recursive descendant subdirectory count (0 for files).
    pub dir_count: u32,
    pub flags: NodeFlags,
    /// Soft-delete tombstone set when the user moves an item to the Trash.
    pub removed: bool,
}

impl FileNode {
    #[inline]
    pub fn is_dir(&self) -> bool {
        self.flags.contains(NodeFlags::DIR)
    }

    #[inline]
    pub fn is_hidden(&self) -> bool {
        self.flags.contains(NodeFlags::HIDDEN)
    }

    #[inline]
    pub fn is_access_denied(&self) -> bool {
        self.flags.contains(NodeFlags::ACCESS_DENIED)
    }

    #[inline]
    pub fn is_symlink(&self) -> bool {
        self.flags.contains(NodeFlags::SYMLINK)
    }

    #[inline]
    pub fn total_items(&self) -> u64 {
        u64::from(self.file_count) + u64::from(self.dir_count)
    }
}

/// Sortable columns in the Disk Space Analyzer tree table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiskSortColumn {
    Name,
    #[default]
    LogicalSize,
    AllocatedSize,
    PercentOfParent,
    ItemCount,
    Modified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSortSpec {
    pub column: DiskSortColumn,
    pub descending: bool,
}

impl Default for DiskSortSpec {
    fn default() -> Self {
        Self {
            column: DiskSortColumn::LogicalSize,
            descending: true,
        }
    }
}

/// Flattened visible row produced by traversing expanded directories in `DiskTree`.
#[derive(Debug, Clone, Copy)]
pub struct VisibleRow {
    pub id: NodeId,
    pub depth: u16,
    pub has_children: bool,
    pub is_expanded: bool,
    pub percent_of_parent: f32,
}

/// Aggregated statistics for a single file extension across the scanned tree.
#[derive(Debug, Clone)]
pub struct ExtensionStat {
    pub ext: String,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub file_count: u64,
    pub percent_of_total: f32,
}

/// Extension IDs have the same capacity as node IDs: every file can have a distinct suffix.
#[derive(Debug, Clone)]
pub struct ExtInterner {
    to_id: HashMap<Arc<str>, u32>,
    strings: Vec<Arc<str>>,
    /// Reuse one lookup key across files, even for mixed-case suffixes.
    lookup: String,
}

impl Default for ExtInterner {
    fn default() -> Self {
        Self {
            to_id: HashMap::new(),
            strings: vec![Arc::from("")],
            lookup: String::new(),
        }
    }
}

impl ExtInterner {
    pub fn intern(&mut self, ext: &str) -> u32 {
        if ext.is_empty() {
            return 0;
        }
        ext.clone_into(&mut self.lookup);
        self.lookup.make_ascii_lowercase();
        if let Some(&id) = self.to_id.get(self.lookup.as_str()) {
            return id;
        }
        let id = u32::try_from(self.strings.len()).expect("more extensions than disk nodes");
        let suffix = Arc::from(self.lookup.as_str());
        self.strings.push(Arc::clone(&suffix));
        self.to_id.insert(suffix, id);
        id
    }

    #[inline]
    pub fn resolve(&self, id: u32) -> &str {
        self.strings
            .get(id as usize)
            .map(AsRef::as_ref)
            .unwrap_or("")
    }
}

/// Modification time in Unix seconds; 0 when it cannot be read or is before 1970.
pub fn modified_secs(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

/// The modification time of `path` for [`DiskTree::remove_missing`]: `None` only when it is
/// not there; 0 (no time) when it is there but cannot be read, as under a folder without
/// search permission, so it is kept.
pub fn disk_modified(path: &Path) -> Option<i64> {
    match path.symlink_metadata() {
        Ok(meta) => Some(modified_secs(&meta)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(0),
    }
}

/// One root a scan actually walked, for [`DiskTree::covers_change`]: the path as scanned and
/// shown, the same folder resolved once when the scan ran (so a folder opened through a link
/// also covers the real paths the Trash restores to), and the mount points of other
/// filesystems the scan left out.
#[derive(Debug, Clone)]
pub(crate) struct ScanScope {
    display_root: PathBuf,
    real_root: Option<PathBuf>,
    excluded_mounts: HashSet<PathBuf>,
}

impl ScanScope {
    pub(crate) fn new(
        display_root: PathBuf,
        real_root: Option<PathBuf>,
        excluded_mounts: HashSet<PathBuf>,
    ) -> Self {
        Self {
            display_root,
            real_root,
            excluded_mounts,
        }
    }

    /// Whether a change at `path` can change what a scan of this root showed: `path` is the
    /// root or below it, or an ancestor of it (changing there changes the root's own entry).
    /// A path at or below a mount point the scan left out is not covered.
    fn covers(&self, path: &Path) -> bool {
        let overlaps = |root: &Path| path.starts_with(root) || root.starts_with(path);
        let within_scope =
            overlaps(&self.display_root) || self.real_root.as_deref().is_some_and(overlaps);
        within_scope && !path.ancestors().any(|p| self.excluded_mounts.contains(p))
    }
}

/// Arena-backed filesystem snapshot for Disk Space Analyzer.
#[derive(Debug, Clone)]
pub struct DiskTree {
    pub nodes: Vec<FileNode>,
    pub root: NodeId,
    /// Base filesystem path corresponding to `root`. Empty for multi-drive virtual roots (All Drives).
    pub root_path: PathBuf,
    pub is_virtual_multi_root: bool,
    /// The real names of nodes whose names are not UTF-8; their `name` shows the bytes it
    /// cannot as U+FFFD, and paths to act on are built from these.
    pub raw_names: HashMap<NodeId, OsString>,
    /// From each hard link to the next path the scan saw for that file.
    pub(crate) next_hard_link: HashMap<NodeId, NodeId>,
    pub total_files: u64,
    pub total_dirs: u64,
    pub total_denied: u64,
    pub extensions: ExtInterner,
    /// The roots this tree is a scan of: seeded from `root_path` by [`DiskTree::new_root`]
    /// (empty for the virtual All Drives root, which gains each drive's scope when combined),
    /// and replaced by the scanner with the resolved root and excluded mounts.
    pub(crate) change_scopes: Vec<ScanScope>,
}

/// What [`DiskTree::sum_children`] adds up for one folder.
#[derive(Default)]
struct ChildSums {
    logical_size: u64,
    allocated_size: u64,
    file_count: u32,
    dir_count: u32,
    modified_ts: i64,
}

impl DiskTree {
    pub fn new_root(
        name: impl Into<Arc<str>>,
        root_path: PathBuf,
        is_virtual_multi_root: bool,
    ) -> Self {
        let change_scopes = if is_virtual_multi_root {
            Vec::new()
        } else {
            vec![ScanScope::new(root_path.clone(), None, HashSet::new())]
        };
        let root_node = FileNode {
            parent: None,
            first_child: None,
            next_sibling: None,
            name: name.into(),
            ext_id: 0,
            logical_size: 0,
            allocated_size: 0,
            modified_ts: 0,
            file_count: 0,
            dir_count: 0,
            flags: NodeFlags::DIR,
            removed: false,
        };
        Self {
            nodes: vec![root_node],
            root: 0,
            root_path,
            is_virtual_multi_root,
            raw_names: HashMap::new(),
            next_hard_link: HashMap::new(),
            total_files: 0,
            total_dirs: 0,
            total_denied: 0,
            extensions: ExtInterner::default(),
            change_scopes,
        }
    }

    /// Reserves space in the node arena to minimize reallocations on large volumes.
    pub fn reserve_nodes(&mut self, additional: usize) {
        self.nodes.reserve(additional);
    }

    /// Appends a child node under `parent_id` and links it into the parent's sibling chain.
    pub fn add_node(
        &mut self,
        parent_id: NodeId,
        name: impl Into<Arc<str>>,
        logical_size: u64,
        allocated_size: u64,
        modified_ts: i64,
        flags: NodeFlags,
    ) -> NodeId {
        let name_arc: Arc<str> = name.into();
        let ext_id = if flags.contains(NodeFlags::DIR) {
            0
        } else {
            extract_extension(&name_arc)
                .map(|e| self.extensions.intern(e))
                .unwrap_or(0)
        };

        let id = self.nodes.len() as NodeId;
        let prev_first = self.nodes[parent_id as usize].first_child;
        self.nodes[parent_id as usize].first_child = Some(id);

        self.nodes.push(FileNode {
            parent: Some(parent_id),
            first_child: None,
            next_sibling: prev_first,
            name: name_arc,
            ext_id,
            logical_size,
            allocated_size,
            modified_ts,
            file_count: 0,
            dir_count: 0,
            flags,
            removed: false,
        });
        id
    }

    #[inline]
    pub fn get(&self, id: NodeId) -> Option<&FileNode> {
        self.nodes.get(id as usize)
    }

    #[inline]
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut FileNode> {
        self.nodes.get_mut(id as usize)
    }

    #[inline]
    pub fn ext_str(&self, id: NodeId) -> &str {
        self.get(id)
            .map(|n| self.extensions.resolve(n.ext_id))
            .unwrap_or("")
    }

    /// Node `id` when it is listed: not removed, and not hidden unless `show_hidden` (the root
    /// always is).
    fn shown_node(&self, id: NodeId, show_hidden: bool) -> Option<&FileNode> {
        let node = self.get(id)?;
        let shown = !node.removed && (id == self.root || show_hidden || !node.is_hidden());
        shown.then_some(node)
    }

    /// Whether `id` is a folder with a listed child (see [`Self::shown_node`]).
    pub fn has_shown_children(&self, id: NodeId, show_hidden: bool) -> bool {
        self.get(id).is_some_and(FileNode::is_dir)
            && self.shown_children(id, show_hidden).next().is_some()
    }

    /// Direct children of `parent_id` that are listed (see [`Self::shown_node`]).
    fn shown_children(&self, parent_id: NodeId, show_hidden: bool) -> impl Iterator<Item = NodeId> {
        self.children(parent_id)
            .filter(move |&cid| self.shown_node(cid, show_hidden).is_some())
    }

    /// Iterates direct non-removed child IDs of `parent_id`.
    pub fn children(&self, parent_id: NodeId) -> ChildIter<'_> {
        let next = self.get(parent_id).and_then(|n| n.first_child);
        ChildIter {
            nodes: &self.nodes,
            next,
        }
    }

    /// Reconstructs the full OS path for `id`. Returns `None` for the virtual multi-drive root.
    pub fn full_path(&self, id: NodeId) -> Option<PathBuf> {
        if id == self.root {
            if self.is_virtual_multi_root {
                return None;
            }
            return Some(self.root_path.clone());
        }

        let mut segments: Vec<&OsStr> = Vec::with_capacity(12);
        let mut cursor = Some(id);
        while let Some(cid) = cursor {
            let node = self.get(cid)?;
            if cid == self.root {
                break;
            }
            segments.push(self.disk_name(cid));
            cursor = node.parent;
        }
        segments.reverse();
        // In an All Drives tree `root_path` is empty and the first segment is a drive's mount
        // path.
        let mut path = self.root_path.clone();
        for seg in segments {
            path.push(seg);
        }
        Some(path)
    }

    /// The listed node at `path`, found by name from the root; in an All Drives scan, from the
    /// drive with the longest mount path above it.
    pub fn find_path(&self, path: &Path) -> Option<NodeId> {
        let (mut id, rest) = if self.is_virtual_multi_root {
            self.children(self.root)
                .filter_map(|drive| Some((drive, path.strip_prefix(self.full_path(drive)?).ok()?)))
                .min_by_key(|(_, rest)| rest.components().count())?
        } else {
            (self.root, path.strip_prefix(&self.root_path).ok()?)
        };
        for part in rest.components() {
            id = self
                .children(id)
                .find(|&child| self.disk_name(child) == part.as_os_str())?;
        }
        Some(id)
    }

    /// Whether a change at `path` (a Trash Undo/Redo restoring or re-trashing it) can make
    /// this scan's totals stale. The changed item need not be in the tree: a restored item
    /// is absent until the next scan. It matches when it is below a scanned root, the root
    /// itself, or an ancestor of the root. A volume scan does not cover paths on other
    /// filesystems mounted below it, which it left out; a folder scan covers every mount
    /// below it, as it walked them. Matching is by path only, with no filesystem access.
    pub fn covers_change(&self, path: &Path) -> bool {
        if path.as_os_str().is_empty() {
            return false;
        }
        self.change_scopes.iter().any(|scope| scope.covers(path))
    }

    /// Soft-removes `id`, or else each node under it, whose path is gone (`modified` gives the
    /// modification time of a path still on disk), so a delete that failed part of the way
    /// takes out what it did delete. A folder that lost an entry takes its new time on disk, as
    /// a rescan would show. Returns whether any node was removed.
    pub fn remove_missing(&mut self, id: NodeId, modified: &impl Fn(&Path) -> Option<i64>) -> bool {
        let Some(path) = self.full_path(id) else {
            return false;
        };
        if modified(&path).is_some() {
            let children: Vec<NodeId> = self.children(id).collect();
            let mut removed = false;
            for child in children {
                removed |= self.remove_missing(child, modified);
            }
            return removed;
        }
        if !self.remove_subtree_soft(id) {
            return false;
        }
        if let Some(parent) = self.get(id).and_then(|n| n.parent)
            && let Some(time) = self.full_path(parent).and_then(|p| modified(&p))
        {
            self.raise_modified(parent, time);
        }
        true
    }

    /// Makes `time` the modification time of `id` and its ancestors where it is newer: a
    /// folder shows the newest time of itself and its contents.
    pub fn raise_modified(&mut self, id: NodeId, time: i64) {
        let mut cursor = Some(id);
        while let Some(node_id) = cursor {
            let node = &mut self.nodes[node_id as usize];
            node.modified_ts = node.modified_ts.max(time);
            cursor = node.parent;
        }
    }

    /// The name of node `id` on disk (`raw_names` for one that is not UTF-8).
    fn disk_name(&self, id: NodeId) -> &OsStr {
        self.raw_names.get(&id).map_or_else(
            || OsStr::new(&*self.nodes[id as usize].name),
            OsString::as_os_str,
        )
    }

    /// Computes percentage of parent's logical size (`0.0..=100.0`).
    pub fn percent_of_parent(&self, id: NodeId) -> f32 {
        let Some(node) = self.get(id) else {
            return 0.0;
        };
        let Some(parent_id) = node.parent else {
            return 100.0;
        };
        let Some(parent) = self.get(parent_id) else {
            return 0.0;
        };
        if parent.logical_size == 0 {
            0.0
        } else {
            ((node.logical_size as f64 / parent.logical_size as f64) * 100.0).clamp(0.0, 100.0)
                as f32
        }
    }

    /// Computes bottom-up recursive logical/allocated sizes, file/dir counts, and totals in O(N).
    pub fn finalize_rollups(&mut self) {
        if self.nodes.is_empty() {
            return;
        }
        let mut total_files = 0u64;
        let mut total_dirs = 0u64;
        let mut total_denied = 0u64;

        // Children come after their parent in the order, so the reverse sums them first.
        for id in self.rollup_order().into_iter().rev() {
            let node_flags = self.nodes[id as usize].flags;
            if node_flags.contains(NodeFlags::ACCESS_DENIED) {
                total_denied += 1;
            }
            if !node_flags.contains(NodeFlags::DIR) {
                total_files += 1;
                continue;
            }
            if id != self.root {
                total_dirs += 1;
            }
            let sums = self.sum_children(id);
            let dir = &mut self.nodes[id as usize];
            dir.logical_size = sums.logical_size;
            dir.allocated_size = sums.allocated_size;
            dir.file_count = sums.file_count;
            dir.dir_count = sums.dir_count;
            dir.modified_ts = sums.modified_ts;
        }

        self.total_files = total_files;
        self.total_dirs = total_dirs;
        self.total_denied = total_denied;
    }

    /// The nodes not removed, each before its children (depth first from the root).
    fn rollup_order(&self) -> Vec<NodeId> {
        let mut order: Vec<NodeId> = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<NodeId> = Vec::with_capacity(256);
        stack.push(self.root);
        while let Some(id) = stack.pop() {
            order.push(id);
            stack.extend(
                self.children(id)
                    .filter(|&cid| !self.nodes[cid as usize].removed),
            );
        }
        order
    }

    /// The totals of folder `id`'s children not removed (whose own totals are final), and the
    /// latest change time of the folder and those children.
    fn sum_children(&self, id: NodeId) -> ChildSums {
        let mut sums = ChildSums {
            modified_ts: self.nodes[id as usize].modified_ts,
            ..ChildSums::default()
        };
        for cid in self.children(id) {
            let c = &self.nodes[cid as usize];
            if c.removed {
                continue;
            }
            sums.logical_size = sums.logical_size.saturating_add(c.logical_size);
            sums.allocated_size = sums.allocated_size.saturating_add(c.allocated_size);
            sums.modified_ts = sums.modified_ts.max(c.modified_ts);
            if c.is_dir() {
                sums.dir_count = sums.dir_count.saturating_add(1).saturating_add(c.dir_count);
                sums.file_count = sums.file_count.saturating_add(c.file_count);
            } else {
                sums.file_count = sums.file_count.saturating_add(1);
            }
        }
        sums
    }

    /// Return the denied count and the files whose bytes may still belong to
    /// another link. Mark the whole subtree before looking for surviving paths.
    fn mark_subtree_removed(&mut self, id: NodeId) -> (u64, Vec<NodeId>) {
        let mut stack = vec![id];
        let mut owners = Vec::new();
        let mut denied = 0u64;
        while let Some(cur) = stack.pop() {
            let n = &mut self.nodes[cur as usize];
            if n.removed {
                continue;
            }
            n.removed = true;
            if (n.logical_size != 0 || n.allocated_size != 0)
                && self.next_hard_link.contains_key(&cur)
            {
                owners.push(cur);
            }
            if n.flags.contains(NodeFlags::ACCESS_DENIED) {
                denied += 1;
            }
            let mut child = n.first_child;
            while let Some(cid) = child {
                let next = self.nodes[cid as usize].next_sibling;
                stack.push(cid);
                child = next;
            }
        }
        (denied, owners)
    }

    /// Skip links removed earlier or in this same subtree.
    fn take_next_link(&mut self, mut id: NodeId) -> Option<NodeId> {
        while let Some(next) = self.next_hard_link.remove(&id) {
            if !self.nodes[next as usize].removed {
                return Some(next);
            }
            id = next;
        }
        None
    }

    /// A link already counted as a file. Only its bytes and its parents' bytes change.
    fn transfer_link_sizes(&mut self, owner: NodeId) {
        let mut cursor = self.take_next_link(owner);
        let old = &self.nodes[owner as usize];
        let (logical, allocated) = (old.logical_size, old.allocated_size);
        while let Some(id) = cursor {
            let node = &mut self.nodes[id as usize];
            node.logical_size = node.logical_size.saturating_add(logical);
            node.allocated_size = node.allocated_size.saturating_add(allocated);
            cursor = node.parent;
        }
    }

    /// Remove the subtree and update affected ancestors and hard links without a rescan.
    pub fn remove_subtree_soft(&mut self, id: NodeId) -> bool {
        if id == self.root {
            return false;
        }
        let Some(node) = self.get(id) else {
            return false;
        };
        if node.removed {
            return false;
        }

        let logical_delta = node.logical_size;
        let allocated_delta = node.allocated_size;
        let is_dir = node.is_dir();
        let files_delta = if is_dir { node.file_count } else { 1 };
        let dirs_delta = if is_dir {
            node.dir_count.saturating_add(1)
        } else {
            0
        };
        let parent_start = node.parent;

        let (denied_delta, owners) = self.mark_subtree_removed(id);
        let mut cursor = parent_start;
        while let Some(pid) = cursor {
            let p = &mut self.nodes[pid as usize];
            p.logical_size = p.logical_size.saturating_sub(logical_delta);
            p.allocated_size = p.allocated_size.saturating_sub(allocated_delta);
            p.file_count = p.file_count.saturating_sub(files_delta);
            p.dir_count = p.dir_count.saturating_sub(dirs_delta);
            cursor = p.parent;
        }

        for owner in owners {
            self.transfer_link_sizes(owner);
        }
        self.total_files = self.total_files.saturating_sub(u64::from(files_delta));
        self.total_dirs = self.total_dirs.saturating_sub(u64::from(dirs_delta));
        self.total_denied = self.total_denied.saturating_sub(denied_delta);
        true
    }
}

pub struct ChildIter<'a> {
    nodes: &'a [FileNode],
    next: Option<NodeId>,
}

impl Iterator for ChildIter<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(id) = self.next {
            let node = &self.nodes[id as usize];
            self.next = node.next_sibling;
            if !node.removed {
                return Some(id);
            }
        }
        None
    }
}

fn extract_extension(name: &str) -> Option<&str> {
    let dot = name.rfind('.')?;
    if dot == 0 || dot + 1 >= name.len() {
        return None;
    }
    let ext = &name[dot + 1..];
    if ext.len() > 24 || ext.contains([' ', '\\', '/']) {
        return None;
    }
    Some(ext)
}

mod views;

#[cfg(test)]
mod tests;
