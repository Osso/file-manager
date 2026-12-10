//! Live disk analyzer state and derived view data.

use super::*;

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

#[derive(Debug, Clone)]
pub struct DiskTrashConfirm {
    pub node_id: NodeId,
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub permanent: bool,
}

/// Returns `true` only when `path` is a file or folder inside a volume: not `/` and not a mount
/// point (an "All Drives" row is a whole drive), so a delete never takes a volume.
pub fn is_deletable_disk_path(path: &std::path::Path) -> bool {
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
    pub tree_version: u64,
    pub active_tab: DiskAnalyzerTab,
    pub sort: DiskSortSpec,
    pub expanded: HashSet<NodeId>,
    pub visible_rows: Vec<VisibleRow>,
    pub top_files: Vec<NodeId>,
    pub ext_stats: Vec<ExtensionStat>,
    pub filter_input: Entity<InputState>,
    pub filter_query: String,
    pub ext_filter: Option<String>,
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
    _filter_sub: Subscription,
}

impl DiskAnalyzerState {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter analyzed items..."));
        let filter_sub = cx.subscribe_in(
            &filter_input,
            window,
            |this, state, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    if this.disk_analyzer.filter_query != val {
                        this.disk_analyzer.filter_query = val;
                        let show_hidden = this.settings.show_hidden_files;
                        this.disk_analyzer.rebuild_views(show_hidden);
                        cx.notify();
                    }
                }
            },
        );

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
            _filter_sub: filter_sub,
        }
    }

    /// Drops the node `node_id`, deleted or trashed, from the tree scanned as `tree_version`; a
    /// selection or treemap root on it moves to the root. A scan finished since then numbers its
    /// nodes anew, so `node_id` may be another item there: that tree stays as it is.
    pub fn forget_removed_node(&mut self, tree_version: u64, node_id: NodeId) {
        if tree_version == self.tree_version
            && let Some(ref mut tree_arc) = self.tree
        {
            let tree_mut = Arc::make_mut(tree_arc);
            tree_mut.remove_subtree_soft(node_id);
            self.tree_version = self.tree_version.wrapping_add(1);
            if self.selected_node == Some(node_id) {
                self.selected_node = Some(tree_mut.root);
            }
            if self.treemap_root == Some(node_id) {
                self.treemap_root = Some(tree_mut.root);
            }
        }
        self.treemap_hovered = None;
        self.list_hovered = None;
    }

    pub fn rebuild_views(&mut self, show_hidden: bool) {
        let Some(tree) = &self.tree else {
            self.visible_rows.clear();
            self.top_files.clear();
            self.ext_stats.clear();
            return;
        };

        self.visible_rows = tree.flatten_visible(
            &self.expanded,
            self.sort,
            show_hidden,
            &self.filter_query,
            self.denied_only,
        );
        self.top_files = tree.top_files(
            2_500,
            show_hidden,
            &self.filter_query,
            self.ext_filter.as_deref(),
            self.denied_only,
        );
        self.ext_stats = tree.extension_stats(show_hidden);
        self.drop_hidden_selection();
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
            self.confirm_trash = None;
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
