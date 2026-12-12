//! The lists the analyzer shows from a tree: the visible tree rows, the largest files and the
//! extension totals, each sorted.

use super::*;

/// A trimmed, lower-case name substring filter shared by the filtered tree
/// flattening and the top-files list. An empty needle matches every name
/// without lower-casing or allocating.
struct NameFilter {
    needle: String,
}

impl NameFilter {
    fn new(query: &str) -> Self {
        let trimmed = query.trim();
        let needle = if trimmed.is_empty() {
            String::new()
        } else {
            trimmed.to_lowercase()
        };
        Self { needle }
    }

    fn is_empty(&self) -> bool {
        self.needle.is_empty()
    }

    /// ASCII names are lower-cased into the caller's reusable `buffer`;
    /// non-ASCII names keep `str::to_lowercase` semantics exactly.
    fn matches(&self, name: &str, buffer: &mut String) -> bool {
        if self.needle.is_empty() {
            return true;
        }
        if !name.is_ascii() {
            return name.to_lowercase().contains(&self.needle);
        }
        buffer.clear();
        buffer.extend(name.bytes().map(|byte| byte.to_ascii_lowercase() as char));
        buffer.contains(self.needle.as_str())
    }
}

/// The filters of [`DiskTree::top_files`].
struct TopFilesFilter {
    name_filter: NameFilter,
    /// Lower-case extension without the dot.
    ext: Option<String>,
    /// Only items that could not be read: denied folders and denied files.
    denied_only: bool,
}

impl TopFilesFilter {
    fn matches_name(&self, node: &FileNode, buffer: &mut String) -> bool {
        self.name_filter.matches(&node.name, buffer)
    }

    /// Whether `node` (not the root) is listed: a file that passes every filter, or with
    /// `denied_only` a denied folder whose name matches.
    fn keeps(&self, tree: &DiskTree, node: &FileNode, buffer: &mut String) -> bool {
        if node.is_dir() {
            return self.denied_only && node.is_access_denied() && self.matches_name(node, buffer);
        }
        if self.denied_only && !node.is_access_denied() {
            return false;
        }
        if let Some(ext) = &self.ext
            && tree.extensions.resolve(node.ext_id) != ext.as_str()
        {
            return false;
        }
        self.matches_name(node, buffer)
    }
}

impl DiskTree {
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
        if !name_filter.is_empty() || denied_only {
            return self.flatten_filtered(&name_filter, denied_only, show_hidden, sort);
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

    fn flatten_filtered(
        &self,
        name_filter: &NameFilter,
        denied_only: bool,
        show_hidden: bool,
        sort: DiskSortSpec,
    ) -> Vec<VisibleRow> {
        let mut buffer = String::new();
        let mut matched: Vec<NodeId> = Vec::with_capacity(256);
        let mut stack = vec![self.root];

        while let Some(id) = stack.pop() {
            let Some(node) = self.shown_node(id, show_hidden) else {
                continue;
            };
            let passes = (!denied_only || node.is_access_denied())
                && name_filter.matches(&node.name, &mut buffer);
            if id != self.root && passes {
                matched.push(id);
            }
            if node.is_dir() {
                stack.extend(self.children(id));
            }
        }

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
        ext_filter: Option<&str>,
        denied_only: bool,
    ) -> Vec<NodeId> {
        let filter = TopFilesFilter {
            name_filter: NameFilter::new(filter_query),
            ext: ext_filter
                .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
                .filter(|e| !e.is_empty()),
            denied_only,
        };

        let mut buffer = String::new();
        let mut files: Vec<NodeId> = Vec::with_capacity(limit.min(4096));
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.shown_node(id, show_hidden) else {
                continue;
            };
            if node.is_dir() {
                stack.extend(self.children(id));
            }
            if id != self.root && filter.keeps(self, node, &mut buffer) {
                files.push(id);
            }
        }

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
        let mut stack = vec![self.root];

        while let Some(id) = stack.pop() {
            let Some(node) = self.shown_node(id, show_hidden) else {
                continue;
            };
            if node.is_dir() {
                stack.extend(self.children(id));
            } else {
                let entry = buckets.entry(node.ext_id).or_insert((0, 0, 0));
                entry.0 = entry.0.saturating_add(node.logical_size);
                entry.1 = entry.1.saturating_add(node.allocated_size);
                entry.2 = entry.2.saturating_add(1);
                total_bytes = total_bytes.saturating_add(node.logical_size);
            }
        }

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
        let raw = self.extensions.resolve(ext_id);
        let ext = if raw.is_empty() {
            "(no extension)".to_string()
        } else {
            format!(".{raw}")
        };
        let percent_of_total = if total_bytes == 0 {
            0.0
        } else {
            (logical_size as f64 / total_bytes as f64 * 100.0).clamp(0.0, 100.0) as f32
        };
        ExtensionStat {
            ext,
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
