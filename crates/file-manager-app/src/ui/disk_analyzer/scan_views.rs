use super::*;

#[derive(Clone, Default, PartialEq, Eq)]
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
            2_500,
            self.show_hidden,
            &self.filter_query,
            self.ext_filter.as_deref(),
            self.denied_only,
        )
    }

    pub(crate) fn prepare(&self, tree: &DiskTree) -> ScanViews {
        ScanViews {
            visible_rows: self.rows(tree, &HashSet::from([tree.root])),
            top_files: self.files(tree),
            ext_stats: tree.extension_stats(self.show_hidden),
        }
    }
}

#[cfg(test)]
mod tests;
