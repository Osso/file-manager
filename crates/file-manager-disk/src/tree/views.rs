//! The lists the analyzer shows from a tree: the visible tree rows, the largest files and the
//! extension totals, each sorted.

use super::*;

/// An ASCII name can only match an ASCII needle after lowercasing (e.g. K → k).
struct NameFilter {
    needle: String,
    ascii_buffer: Option<String>,
}

impl NameFilter {
    fn new(query: &str) -> Self {
        let needle = query.trim().to_lowercase();
        let ascii_buffer = needle.is_ascii().then(String::new);
        Self {
            needle,
            ascii_buffer,
        }
    }

    fn matches(&mut self, name: &str) -> bool {
        if self.needle.is_empty() {
            return true;
        }
        if !name.is_ascii() {
            // Lowercase the whole name: a Greek sigma depends on the surrounding text.
            return name.to_lowercase().contains(&self.needle);
        }
        let Some(buffer) = &mut self.ascii_buffer else {
            return false;
        };
        if name.len() < self.needle.len() {
            return false;
        }
        name.clone_into(buffer);
        buffer.make_ascii_lowercase();
        buffer.contains(&self.needle)
    }
}

fn normalize_extension(ext: Option<&OsStr>) -> Option<OsString> {
    let ext = ext?;
    let lower = match ext.to_str() {
        // A suffix selected from Extensions can itself be whitespace.
        Some(text) => text.trim_start_matches('.').to_ascii_lowercase().into(),
        None => ext.to_ascii_lowercase(),
    };
    (!lower.is_empty()).then_some(lower)
}

impl DiskTree {
    /// Visit each listed descendant in scan traversal order. A hidden folder hides its contents.
    fn visit_shown(&self, show_hidden: bool, mut visit: impl FnMut(NodeId, &FileNode)) {
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.shown_node(id, show_hidden) else {
                continue;
            };
            if node.is_dir() {
                stack.extend(self.children(id));
            }
            if id != self.root {
                visit(id, node);
            }
        }
    }

    /// Top Files can show denied folders, which have no extension to compare.
    fn top_file_candidate(
        &self,
        node: &FileNode,
        denied_only: bool,
        suffix: Option<&OsStr>,
    ) -> bool {
        if node.is_dir() {
            return denied_only;
        }
        suffix.is_none_or(|ext| self.extensions.suffix(node.ext_id).as_ref() == ext)
    }

    /// Flattens expanded nodes into display rows sorted per `sort`, honoring hidden/filter options.
    pub fn flatten_visible(
        &self,
        expanded: &HashSet<NodeId>,
        sort: DiskSortSpec,
        show_hidden: bool,
        filter_query: &str,
        denied_only: bool,
    ) -> Vec<VisibleRow> {
        let name_filter = NameFilter::new(filter_query);
        if !name_filter.needle.is_empty() || denied_only {
            let ids = self.matching_ids(name_filter, denied_only, show_hidden);
            return self.filtered_rows(ids, sort);
        }

        let mut rows = Vec::with_capacity(512);
        let mut stack: Vec<(NodeId, u16)> = vec![(self.root, 0)];

        while let Some((id, depth)) = stack.pop() {
            if self.shown_node(id, show_hidden).is_none() {
                continue;
            }
            let has_children = self.has_shown_children(id, show_hidden);
            let is_expanded = has_children && expanded.contains(&id);

            rows.push(VisibleRow {
                id,
                depth,
                has_children,
                is_expanded,
                percent_of_parent: self.percent_of_parent(id),
            });

            if is_expanded {
                let mut kids: Vec<NodeId> = self.shown_children(id, show_hidden).collect();
                self.sort_ids(&mut kids, sort);
                for &cid in kids.iter().rev() {
                    stack.push((cid, depth.saturating_add(1)));
                }
            }
        }

        rows
    }

    fn matching_ids(
        &self,
        mut filter: NameFilter,
        denied_only: bool,
        show_hidden: bool,
    ) -> Vec<NodeId> {
        let mut matched = Vec::with_capacity(256);
        self.visit_shown(show_hidden, |id, node| {
            if (!denied_only || node.is_access_denied()) && filter.matches(&node.name) {
                matched.push(id);
            }
        });
        matched
    }

    /// A name or access filter makes the tree flat. Collect Top Files before sorting
    /// the tree, so equal names and sizes still reach the limit in traversal order.
    pub fn filtered_lists(
        &self,
        sort: DiskSortSpec,
        show_hidden: bool,
        filter_query: &str,
        ext_filter: Option<&OsStr>,
        denied_only: bool,
        limit: usize,
    ) -> (Vec<VisibleRow>, Vec<NodeId>) {
        let ids = self.matching_ids(NameFilter::new(filter_query), denied_only, show_hidden);
        let suffix = normalize_extension(ext_filter);
        let files = ids
            .iter()
            .copied()
            .filter(|&id| {
                self.top_file_candidate(&self.nodes[id as usize], denied_only, suffix.as_deref())
            })
            .collect();
        let top = self.largest_files(files, limit);
        (self.filtered_rows(ids, sort), top)
    }

    fn filtered_rows(&self, mut matched: Vec<NodeId>, sort: DiskSortSpec) -> Vec<VisibleRow> {
        self.sort_ids(&mut matched, sort);
        matched
            .into_iter()
            .map(|id| VisibleRow {
                id,
                depth: 0,
                has_children: false,
                is_expanded: false,
                percent_of_parent: self.percent_of_parent(id),
            })
            .collect()
    }

    /// Returns up to `limit` largest files matching optional substring, extension, and denied filters.
    pub fn top_files(
        &self,
        limit: usize,
        show_hidden: bool,
        filter_query: &str,
        ext_filter: Option<&OsStr>,
        denied_only: bool,
    ) -> Vec<NodeId> {
        let mut filter = NameFilter::new(filter_query);
        let suffix = normalize_extension(ext_filter);
        let mut files = Vec::with_capacity(limit.min(4096));
        self.visit_shown(show_hidden, |id, node| {
            if (!denied_only || node.is_access_denied())
                && self.top_file_candidate(node, denied_only, suffix.as_deref())
                && filter.matches(&node.name)
            {
                files.push(id);
            }
        });
        self.largest_files(files, limit)
    }

    fn largest_files(&self, mut files: Vec<NodeId>, limit: usize) -> Vec<NodeId> {
        let largest_first = |&a: &NodeId, &b: &NodeId| {
            let (a, b) = (&self.nodes[a as usize], &self.nodes[b as usize]);
            b.logical_size
                .cmp(&a.logical_size)
                .then_with(|| a.name.cmp(&b.name))
        };
        if files.len() > limit {
            files.select_nth_unstable_by(limit, largest_first);
            files.truncate(limit);
        }
        files.sort_unstable_by(largest_first);
        files
    }

    /// Computes per-extension disk usage sorted by descending logical size.
    pub fn extension_stats(&self, show_hidden: bool) -> Vec<ExtensionStat> {
        let mut buckets: HashMap<u32, (u64, u64, u64)> = HashMap::new();
        let mut total_bytes = 0u64;
        self.visit_shown(show_hidden, |_, node| {
            if !node.is_dir() {
                let entry = buckets.entry(node.ext_id).or_insert((0, 0, 0));
                entry.0 = entry.0.saturating_add(node.logical_size);
                entry.1 = entry.1.saturating_add(node.allocated_size);
                entry.2 = entry.2.saturating_add(1);
                total_bytes = total_bytes.saturating_add(node.logical_size);
            }
        });

        let mut stats: Vec<ExtensionStat> = buckets
            .into_iter()
            .map(|(ext_id, sums)| self.extension_stat(ext_id, sums, total_bytes))
            .collect();

        stats.sort_unstable_by(|a, b| {
            b.logical_size
                .cmp(&a.logical_size)
                .then_with(|| b.file_count.cmp(&a.file_count))
                .then_with(|| a.ext.cmp(&b.ext))
        });
        stats
    }

    /// The stat of extension `ext_id` from its (logical, allocated, file count) sums, as a
    /// share of `total_bytes`.
    fn extension_stat(
        &self,
        ext_id: u32,
        (logical_size, allocated_size, file_count): (u64, u64, u64),
        total_bytes: u64,
    ) -> ExtensionStat {
        let label = self.extensions.resolve(ext_id);
        let ext = if label.is_empty() {
            "(no extension)".to_string()
        } else {
            format!(".{label}")
        };
        let percent_of_total = if total_bytes == 0 {
            0.0
        } else {
            (logical_size as f64 / total_bytes as f64 * 100.0).clamp(0.0, 100.0) as f32
        };
        ExtensionStat {
            ext,
            suffix: Arc::clone(self.extensions.suffix(ext_id)),
            logical_size,
            allocated_size,
            file_count,
            percent_of_total,
        }
    }

    pub fn sort_ids(&self, ids: &mut [NodeId], sort: DiskSortSpec) {
        ids.sort_unstable_by(|&a, &b| {
            let na = &self.nodes[a as usize];
            let nb = &self.nodes[b as usize];

            let ord = match sort.column {
                DiskSortColumn::Name => file_manager_core::cmp_names(&na.name, &nb.name),
                DiskSortColumn::LogicalSize => na.logical_size.cmp(&nb.logical_size),
                // Rows of a filtered list have different parents.
                DiskSortColumn::PercentOfParent => self
                    .percent_of_parent(a)
                    .total_cmp(&self.percent_of_parent(b)),
                DiskSortColumn::AllocatedSize => na.allocated_size.cmp(&nb.allocated_size),
                DiskSortColumn::ItemCount => na.total_items().cmp(&nb.total_items()),
                DiskSortColumn::Modified => na.modified_ts.cmp(&nb.modified_ts),
            };

            let ord = if sort.descending { ord.reverse() } else { ord };
            ord.then_with(|| nb.logical_size.cmp(&na.logical_size))
                .then_with(|| file_manager_core::cmp_names(&na.name, &nb.name))
        });
    }
}
