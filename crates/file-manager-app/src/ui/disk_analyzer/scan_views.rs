use super::*;

pub(crate) const TOP_FILE_LIMIT: usize = 2_500;

/// All inputs to the lists on a fresh scan. Only the root starts expanded.
#[derive(Default, PartialEq, Eq)]
pub(crate) struct ViewInputs {
    pub(crate) show_hidden: bool,
    pub(crate) sort: DiskSortSpec,
    pub(crate) filter_query: String,
    pub(crate) ext_filter: Option<Arc<std::ffi::OsStr>>,
    pub(crate) denied_only: bool,
}

pub(crate) struct ScanViews {
    pub(crate) visible_rows: Vec<VisibleRow>,
    pub(crate) top_files: Vec<NodeId>,
    pub(crate) ext_stats: Vec<ExtensionStat>,
}

impl ViewInputs {
    pub(crate) fn rows(&self, tree: &DiskTree, expanded: &HashSet<NodeId>) -> Vec<VisibleRow> {
        tree.flatten_visible(
            expanded,
            self.sort,
            self.show_hidden,
            &self.filter_query,
            self.denied_only,
        )
    }

    pub(crate) fn files(&self, tree: &DiskTree) -> Vec<NodeId> {
        tree.top_files(
            TOP_FILE_LIMIT,
            self.show_hidden,
            &self.filter_query,
            self.ext_filter.as_deref(),
            self.denied_only,
        )
    }

    pub(crate) fn lists(
        &self,
        tree: &DiskTree,
        expanded: &HashSet<NodeId>,
    ) -> (Vec<VisibleRow>, Vec<NodeId>) {
        if self.denied_only || !self.filter_query.trim().is_empty() {
            tree.filtered_lists(
                self.sort,
                self.show_hidden,
                &self.filter_query,
                self.ext_filter.as_deref(),
                self.denied_only,
                TOP_FILE_LIMIT,
            )
        } else {
            (self.rows(tree, expanded), self.files(tree))
        }
    }

    pub(crate) fn prepare(&self, tree: &DiskTree) -> ScanViews {
        let (visible_rows, top_files) = self.lists(tree, &HashSet::from([tree.root]));
        ScanViews {
            visible_rows,
            top_files,
            ext_stats: tree.extension_stats(self.show_hidden),
        }
    }
}

/// The tree and all its lists are published together or discarded together.
pub(crate) struct PreparedScan {
    pub(crate) tree: Arc<DiskTree>,
    pub(crate) elapsed_ms: u64,
    pub(super) views: Result<ScanViews, PathBuf>,
    inputs: ViewInputs,
}

impl PreparedScan {
    pub(crate) fn build(
        mut tree: Arc<DiskTree>,
        elapsed_ms: u64,
        target: Option<&DiskScanTarget>,
        deleted: Vec<PathBuf>,
        inputs: ViewInputs,
    ) -> Self {
        let views = deleted
            .into_iter()
            .try_for_each(|path| {
                if let Some(root) = state::deleted_scan_root(target, &path) {
                    return Err(root);
                }
                state::remove_missing_path(&mut tree, &path);
                Ok(())
            })
            .map(|()| inputs.prepare(&tree));
        Self {
            tree,
            elapsed_ms,
            views,
            inputs,
        }
    }

    pub(crate) fn needs_refresh(&self, current: &ViewInputs, more_deletes: bool) -> bool {
        self.views.is_ok() && (more_deletes || self.inputs != *current)
    }
}

#[cfg(test)]
mod tests;
