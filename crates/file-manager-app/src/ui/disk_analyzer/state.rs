//! Live disk analyzer state and derived view data.

use std::path::Path;

use super::*;

/// The folder `target` scans, when deleting `deleted` took it off the disk.
pub(super) fn deleted_scan_root(
    target: Option<&DiskScanTarget>,
    deleted: &Path,
) -> Option<PathBuf> {
    let root = match target? {
        DiskScanTarget::Folder(path) => path,
        DiskScanTarget::Volume(vol) => &vol.root_path,
        DiskScanTarget::AllFixedDrives => return None,
    };
    (root.starts_with(deleted) && disk_modified(root).is_none()).then(|| root.clone())
}

pub(super) fn remove_missing_path(tree: &mut Arc<DiskTree>, path: &Path) -> bool {
    let Some(id) = tree.find_path(path).filter(|&id| id != tree.root) else {
        return false;
    };
    Arc::make_mut(tree).remove_missing(id, &disk_modified)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiskAnalyzerTab {
    #[default]
    Tree,
    TopFiles,
    Extensions,
}

impl DiskAnalyzerTab {
    pub const ALL: &'static [Self] = &[Self::Tree, Self::TopFiles, Self::Extensions];
}

/// Which inputs changed, independent of the tab currently on screen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiskViewChange {
    /// Scan results, deleted paths or the hidden-files setting.
    Contents,
    /// Folder expansion or sort order.
    TreeLayout,
    /// Name or access-denied filter.
    Filter,
    ExtensionFilter,
}

#[derive(Debug, Clone)]
pub struct DiskTrashConfirm {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub permanent: bool,
}

/// Returns `true` only when `path` is a file or folder inside a volume: not `/` and not a mount
/// point (an "All Drives" row is a whole drive), so a delete never takes a volume.
pub fn is_deletable_disk_path(path: &Path) -> bool {
    path.parent().is_some() && file_manager_platform::is_mount_root(path).is_ok_and(|root| !root)
}

/// Complete live state for the built-in Disk Space Analyzer workspace view.
pub struct DiskAnalyzerState {
    pub target: Option<DiskScanTarget>,
    /// What `tree` is a scan of: a failed or cancelled rescan of another target leaves `tree`
    /// in place, and `target` goes back to this.
    pub tree_target: Option<DiskScanTarget>,
    pub scanning: bool,
    pub scan_generation: u64,
    pub cancel: Arc<AtomicBool>,
    pub progress: Option<DiskScanProgress>,
    pub elapsed_ms: u64,
    pub error: Option<String>,
    pub tree: Option<Arc<DiskTree>>,
    pub(super) out_of_date: bool,
    /// A running scan can cover different paths from the tree still on screen.
    pub history_during_scan: Vec<PathBuf>,
    pub tree_version: u64,
    pub active_tab: DiskAnalyzerTab,
    pub sort: DiskSortSpec,
    pub expanded: HashSet<NodeId>,
    pub visible_rows: Vec<VisibleRow>,
    pub top_files: Vec<NodeId>,
    pub ext_stats: Vec<ExtensionStat>,
    pub filter_input: Entity<InputState>,
    pub filter_query: String,
    pub ext_filter: Option<Arc<std::ffi::OsStr>>,
    pub denied_only: bool,
    pub selected_node: Option<NodeId>,
    pub treemap_root: Option<NodeId>,
    pub show_treemap: bool,
    pub treemap_hovered: Option<NodeId>,
    pub list_hovered: Option<NodeId>,
    pub treemap_cache: Rc<RefCell<TreemapCanvasCache>>,
    pub tree_scroll: UniformListScrollHandle,
    pub files_scroll: UniformListScrollHandle,
    pub ext_scroll: UniformListScrollHandle,
    /// Keyboard-highlighted row of the Extensions tab.
    pub ext_cursor: usize,
    pub confirm_trash: Option<DiskTrashConfirm>,
    pub trashing: bool,
    /// Items deleted while a scan ran: the scan may have listed them before they went, so
    /// they are dropped from its tree when it finishes.
    pub deleted_during_scan: Vec<PathBuf>,
    _filter_sub: Subscription,
}

/// Stores the exact raw `value` (Escape and the input display use it) and returns
/// whether its trimmed text differs from the previous query's trimmed text.
/// Outer-whitespace-only edits keep the trimmed query, so they need no rebuild.
fn replace_filter_query(current: &mut String, value: String) -> bool {
    let trimmed_changed = current.trim() != value.trim();
    *current = value;
    trimmed_changed
}

fn create_disk_filter(
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter analyzed items..."));
    let subscription = cx.subscribe_in(&input, window, |this, state, ev: &InputEvent, _, cx| {
        if !matches!(ev, InputEvent::Change) {
            return;
        }
        let value = state.read(cx).value().to_string();
        if replace_filter_query(&mut this.disk_analyzer.filter_query, value) {
            this.rebuild_disk_views(DiskViewChange::Filter);
        } else {
            this.disk_analyzer.drop_hidden_selection();
        }
        cx.notify();
    });
    (input, subscription)
}

impl DiskAnalyzerState {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let (filter_input, filter_sub) = create_disk_filter(window, cx);

        Self {
            target: None,
            tree_target: None,
            scanning: false,
            scan_generation: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            progress: None,
            elapsed_ms: 0,
            error: None,
            tree: None,
            out_of_date: false,
            history_during_scan: Vec::new(),
            tree_version: 0,
            active_tab: DiskAnalyzerTab::Tree,
            sort: DiskSortSpec::default(),
            expanded: HashSet::new(),
            visible_rows: Vec::new(),
            top_files: Vec::new(),
            ext_stats: Vec::new(),
            filter_input,
            filter_query: String::new(),
            ext_filter: None,
            denied_only: false,
            selected_node: None,
            treemap_root: None,
            show_treemap: true,
            treemap_hovered: None,
            list_hovered: None,
            treemap_cache: Rc::new(RefCell::new(TreemapCanvasCache::default())),
            tree_scroll: UniformListScrollHandle::new(),
            files_scroll: UniformListScrollHandle::new(),
            ext_scroll: UniformListScrollHandle::new(),
            ext_cursor: 0,
            confirm_trash: None,
            trashing: false,
            deleted_during_scan: Vec::new(),
            _filter_sub: filter_sub,
        }
    }

    /// A restored file may be absent from the tree. Match scan roots, not listed nodes.
    pub fn note_trash_history_change(&mut self, path: &Path) {
        self.out_of_date |= self
            .tree
            .as_ref()
            .is_some_and(|tree| tree.covers_change(path));
        if self.scanning {
            self.history_during_scan.push(path.to_owned());
        }
    }

    /// Only replacing the displayed results can clear their warning. A change made while
    /// the new scan was running may have happened after the scanner read that folder.
    pub fn replace_tree(&mut self, tree: Arc<DiskTree>) {
        self.out_of_date = self
            .history_during_scan
            .drain(..)
            .any(|path| tree.covers_change(&path));
        self.tree = Some(tree);
        self.tree_target = self.target.clone();
        self.tree_version = self.tree_version.wrapping_add(1);
    }

    /// Drops what a delete or trash of `path` took off the disk from the tree on screen, which
    /// may be a newer scan than the one it was deleted from: the item, or what is gone under it
    /// when the delete failed part of the way. A selection or treemap root on a dropped node
    /// moves to the root. When the delete took the folder the tree is a scan of, the tree goes
    /// and the analyzer says so.
    pub fn forget_deleted_items(&mut self, path: &Path) {
        if self.tree.is_some()
            && let Some(root) = deleted_scan_root(self.tree_target.as_ref(), path)
        {
            self.discard_deleted_root(root);
        } else if let Some(tree) = &mut self.tree
            && remove_missing_path(tree, path)
        {
            self.tree_version = self.tree_version.wrapping_add(1);
            let dropped =
                |id: Option<NodeId>| id.and_then(|id| tree.get(id)).is_some_and(|n| n.removed);
            if dropped(self.selected_node) {
                self.selected_node = Some(tree.root);
            }
            if dropped(self.treemap_root) {
                self.treemap_root = Some(tree.root);
            }
        }
        self.treemap_hovered = None;
        self.list_hovered = None;
    }

    /// Closes the delete prompt, unless its delete is running: the bar then shows it until the
    /// result arrives.
    pub fn dismiss_trash_prompt(&mut self) {
        if !self.trashing {
            self.confirm_trash = None;
        }
    }

    fn discard_deleted_root(&mut self, root: PathBuf) {
        self.tree = None;
        self.selected_node = None;
        self.treemap_root = None;
        self.error = Some(format!("{} was deleted", root.display()));
        self.visible_rows.clear();
        self.top_files.clear();
        self.ext_stats.clear();
    }

    pub(crate) fn view_inputs(&self, show_hidden: bool) -> ViewInputs {
        ViewInputs {
            sort: self.sort,
            filter_query: self.filter_query.clone(),
            ext_filter: self.ext_filter.clone(),
            denied_only: self.denied_only,
            show_hidden,
        }
    }

    pub(crate) fn rebuild_views(&mut self, change: DiskViewChange, show_hidden: bool) {
        let Some(tree) = &self.tree else {
            return;
        };
        let inputs = self.view_inputs(show_hidden);
        match change {
            DiskViewChange::TreeLayout => {
                self.visible_rows = inputs.rows(tree, &self.expanded);
            }
            DiskViewChange::ExtensionFilter => {
                self.top_files = inputs.files(tree);
            }
            DiskViewChange::Contents | DiskViewChange::Filter => {
                let (rows, files) = inputs.lists(tree, &self.expanded);
                self.visible_rows = rows;
                self.top_files = files;
            }
        }
        if change == DiskViewChange::Contents {
            self.ext_stats = tree.extension_stats(show_hidden);
        }
        self.reconcile_cursors();
    }

    fn reconcile_cursors(&mut self) {
        self.ext_cursor = self.ext_cursor.min(self.ext_stats.len().saturating_sub(1));
        self.drop_hidden_selection();
    }

    pub(crate) fn install_scan(&mut self, scan: PreparedScan) {
        let root = scan.tree.root;
        self.scanning = false;
        self.progress = None;
        self.error = None;
        self.elapsed_ms = scan.elapsed_ms;
        self.replace_tree(scan.tree);
        self.expanded.clear();
        self.expanded.insert(root);
        self.selected_node = Some(root);
        self.treemap_root = Some(root);
        self.treemap_hovered = None;
        self.list_hovered = None;
        self.dismiss_trash_prompt();
        match scan.views {
            Err(deleted) => self.discard_deleted_root(deleted),
            Ok(views) => {
                self.visible_rows = views.visible_rows;
                self.top_files = views.top_files;
                self.ext_stats = views.ext_stats;
                self.reconcile_cursors();
            }
        }
    }

    /// Clears the selection (and a pending delete of it) when the active list no longer shows
    /// it, so the toolbar and Delete never act on a row a filter has hidden.
    pub fn drop_hidden_selection(&mut self) {
        let shown = self.selected_node.is_none_or(|id| match self.active_tab {
            DiskAnalyzerTab::Tree => self.visible_rows.iter().any(|row| row.id == id),
            DiskAnalyzerTab::TopFiles => self.top_files.contains(&id),
            // The Extensions tab lists no items, so it shows no selection to act on.
            DiskAnalyzerTab::Extensions => false,
        });
        if !shown {
            self.selected_node = None;
            self.dismiss_trash_prompt();
        }
    }

    /// Expands all ancestors of `node_id` so it becomes visible in the Tree-Table.
    pub fn expand_ancestors_of(&mut self, node_id: NodeId) {
        let Some(tree) = &self.tree else {
            return;
        };
        let mut cursor = tree.get(node_id).and_then(|n| n.parent);
        let mut guard = 0u32;
        while let Some(pid) = cursor {
            guard += 1;
            if guard > 256 {
                break;
            }
            self.expanded.insert(pid);
            if pid == tree.root {
                break;
            }
            cursor = tree.get(pid).and_then(|n| n.parent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_delete_takes_the_scanned_folder_only_once_it_and_its_parents_are_gone() {
        let dir = std::env::temp_dir().join(format!("fm-deleted-root-{}", std::process::id()));
        let parent = dir.join("parent");
        let root = parent.join("scanned");
        std::fs::create_dir_all(&root).unwrap();
        let target = DiskScanTarget::Folder(root.clone());

        // Still on disk (a failed delete): the tree stays.
        assert_eq!(deleted_scan_root(Some(&target), &parent), None);
        std::fs::remove_dir_all(&parent).unwrap();
        assert_eq!(deleted_scan_root(Some(&target), &root), Some(root.clone()));
        assert_eq!(
            deleted_scan_root(Some(&target), &parent),
            Some(root.clone())
        );
        // A delete beside or under the scanned folder does not take it.
        assert_eq!(deleted_scan_root(Some(&target), &dir.join("other")), None);
        assert_eq!(deleted_scan_root(Some(&target), &root.join("child")), None);
        assert_eq!(
            deleted_scan_root(Some(&DiskScanTarget::AllFixedDrives), &root),
            None
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn outer_whitespace_only_filter_edits_keep_trimmed_query_and_raw_value() {
        let mut query = String::from("report");
        assert!(!replace_filter_query(&mut query, String::from("report ")));
        assert_eq!(query, "report ");
        assert!(!replace_filter_query(&mut query, String::from("  report")));
        assert_eq!(query, "  report");
        assert!(replace_filter_query(&mut query, String::from("REPORT")));
        assert_eq!(query, "REPORT");
        assert!(replace_filter_query(&mut query, String::from("re port")));
        assert_eq!(query, "re port");
    }

    #[test]
    fn whitespace_only_filter_edits_never_enter_rebuild_path() {
        let mut query = String::new();
        assert!(!replace_filter_query(&mut query, String::from("   ")));
        assert_eq!(query, "   ");
        assert!(!replace_filter_query(&mut query, String::new()));
        assert_eq!(query, "");
        assert!(replace_filter_query(&mut query, String::from("x")));
        assert!(!replace_filter_query(&mut query, String::from(" x ")));
        assert_eq!(query, " x ");
    }
}
