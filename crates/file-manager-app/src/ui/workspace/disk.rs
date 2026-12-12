//! Disk analyzer interactions and scan controls.

use super::*;
use crate::ui::disk_analyzer::PreparedScan;
use file_manager_disk::DiskTree;

impl Workspace {
    /// Shows the Disk Space Analyzer in its own tab (the one open, or a new one) and optionally
    /// starts scanning `target`.
    pub fn open_disk_analyzer(
        &mut self,
        target: Option<DiskScanTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self
            .tabs
            .iter()
            .position(|t| t.model.pane.location == Location::DiskAnalyzer)
        {
            Some(existing_idx) => self.select_tab(existing_idx, window, cx),
            None => self.open_new_tab(Location::DiskAnalyzer, window, cx),
        }

        if let Some(scan_target) = target {
            self.start_disk_scan(scan_target, cx);
        }
        cx.notify();
    }

    /// Opens Disk Space Analyzer targeting the currently active local folder (or volume root).
    pub fn open_disk_analyzer_for_active_folder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.active_local_folder("analyze its space", cx) else {
            return;
        };
        let target = match self.volumes.iter().find(|v| v.root_path == path) {
            Some(vol) => DiskScanTarget::Volume(vol.clone()),
            None => DiskScanTarget::Folder(path),
        };
        self.open_disk_analyzer(Some(target), window, cx);
    }

    /// Starts (or restarts) a background disk space analysis for `target`.
    pub fn start_disk_scan(&mut self, target: DiskScanTarget, cx: &mut Context<Self>) {
        self.disk_analyzer.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.disk_analyzer.cancel = Arc::clone(&cancel);
        self.disk_analyzer.scan_generation = self.disk_analyzer.scan_generation.wrapping_add(1);
        let generation = self.disk_analyzer.scan_generation;

        self.disk_analyzer.target = Some(target.clone());
        self.disk_analyzer.scanning = true;
        self.disk_analyzer.deleted_during_scan.clear();
        self.disk_analyzer.history_during_scan.clear();
        self.disk_analyzer.progress = None;
        self.disk_analyzer.error = None;
        self.disk_analyzer.dismiss_trash_prompt();

        let volumes = self.volumes.clone();
        let tx = self.bg_tx.clone();
        spawn_disk_scan(target, volumes, cancel, move |event| {
            let _ = tx.unbounded_send(BgEvent::Disk(DiskEvent::Scan { generation, event }));
        });
        cx.notify();
    }

    pub fn rescan_disk_analyzer(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.disk_analyzer.target.clone() {
            self.start_disk_scan(target, cx);
        }
    }

    pub fn cancel_disk_scan(&mut self, cx: &mut Context<Self>) {
        self.disk_analyzer.cancel.store(true, Ordering::Relaxed);
        // A result or progress the scan sent just before it saw the cancel is not applied.
        self.disk_analyzer.scan_generation = self.disk_analyzer.scan_generation.wrapping_add(1);
        self.disk_analyzer.scanning = false;
        self.disk_analyzer.progress = None;
        self.pair_disk_target_with_tree();
        cx.notify();
    }

    pub fn pick_disk_analyzer_folder(&mut self, cx: &mut Context<Self>) {
        let initial_dir = match &self.disk_analyzer.target {
            Some(DiskScanTarget::Folder(p)) => Some(p.clone()),
            Some(DiskScanTarget::Volume(v)) => Some(v.root_path.clone()),
            _ => None,
        };
        // A scan started while the picker is open is newer than the folder picked in it.
        let generation = self.disk_analyzer.scan_generation;
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let res = tokio::task::spawn_blocking(move || {
                pick_folder_dialog("Select Folder to Analyze", initial_dir.as_deref())
            })
            .await
            .unwrap_or_else(|e| Err(format!("Folder picker failed: {e}")));
            let _ = tx.unbounded_send(BgEvent::Disk(DiskEvent::PickedFolder { generation, res }));
        });
        cx.notify();
    }

    pub fn set_disk_analyzer_tab(&mut self, tab: DiskAnalyzerTab, cx: &mut Context<Self>) {
        if self.disk_analyzer.active_tab != tab {
            self.disk_analyzer.active_tab = tab;
            self.disk_analyzer.drop_hidden_selection();
            cx.notify();
        }
    }

    pub fn set_disk_sort_column(&mut self, col: DiskSortColumn, cx: &mut Context<Self>) {
        if self.disk_analyzer.sort.column == col {
            self.disk_analyzer.sort.descending = !self.disk_analyzer.sort.descending;
        } else {
            self.disk_analyzer.sort.column = col;
            self.disk_analyzer.sort.descending = col != DiskSortColumn::Name;
        }
        self.rebuild_disk_views(DiskViewChange::TreeLayout);
        cx.notify();
    }

    pub fn toggle_disk_treemap(&mut self, cx: &mut Context<Self>) {
        self.disk_analyzer.show_treemap = !self.disk_analyzer.show_treemap;
        cx.notify();
    }

    pub fn toggle_disk_denied_only(&mut self, cx: &mut Context<Self>) {
        self.disk_analyzer.denied_only = !self.disk_analyzer.denied_only;
        self.rebuild_disk_views(DiskViewChange::Filter);
        cx.notify();
    }

    pub fn set_disk_ext_filter(
        &mut self,
        ext: Option<std::sync::Arc<std::ffi::OsStr>>,
        switch_to_files: bool,
        cx: &mut Context<Self>,
    ) {
        if switch_to_files {
            self.disk_analyzer.active_tab = DiskAnalyzerTab::TopFiles;
        }
        if self.disk_analyzer.ext_filter != ext {
            self.disk_analyzer.ext_filter = ext;
            self.rebuild_disk_views(DiskViewChange::ExtensionFilter);
        } else {
            self.disk_analyzer.drop_hidden_selection();
        }
        cx.notify();
    }

    pub(crate) fn rebuild_disk_views(&mut self, change: DiskViewChange) {
        self.disk_analyzer
            .rebuild_views(change, self.settings.show_hidden_files);
    }

    /// Only the palette clears all filters. Escape and the clear button reset the name.
    pub fn clear_disk_filter(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let da = &mut self.disk_analyzer;
        let lists_changed = !da.filter_query.trim().is_empty() || (all && da.denied_only);
        let extension_changed = all && da.ext_filter.is_some();
        if all {
            da.denied_only = false;
            da.ext_filter = None;
        }
        da.filter_query.clear();
        da.filter_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        if lists_changed {
            self.rebuild_disk_views(DiskViewChange::Filter);
        } else if extension_changed {
            self.rebuild_disk_views(DiskViewChange::ExtensionFilter);
        } else {
            da.drop_hidden_selection();
        }
        cx.notify();
    }

    pub fn toggle_disk_node_expand(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if !self.disk_analyzer.expanded.remove(&id) {
            self.disk_analyzer.expanded.insert(id);
        }
        self.rebuild_disk_views(DiskViewChange::TreeLayout);
        cx.notify();
    }

    pub fn select_disk_node(&mut self, id: NodeId, reveal_in_tree: bool, cx: &mut Context<Self>) {
        self.disk_analyzer.selected_node = Some(id);
        self.disk_analyzer.dismiss_trash_prompt();
        if reveal_in_tree {
            self.disk_analyzer.expand_ancestors_of(id);
            self.rebuild_disk_views(DiskViewChange::TreeLayout);
            if let Some(pos) = self
                .disk_analyzer
                .visible_rows
                .iter()
                .position(|r| r.id == id)
            {
                self.disk_analyzer
                    .tree_scroll
                    .scroll_to_item(pos, ScrollStrategy::Center);
            }
        }
        cx.notify();
    }

    pub fn set_disk_list_hovered(&mut self, id: Option<NodeId>, cx: &mut Context<Self>) {
        if self.disk_analyzer.list_hovered != id {
            self.disk_analyzer.list_hovered = id;
            cx.notify();
        }
    }

    pub fn set_disk_treemap_root(&mut self, id: NodeId, cx: &mut Context<Self>) {
        self.disk_double_click.reset();
        let Some(tree) = &self.disk_analyzer.tree else {
            return;
        };
        let target_dir = match tree.get(id) {
            Some(n) if n.is_dir() => id,
            Some(n) => n.parent.unwrap_or(tree.root),
            None => tree.root,
        };
        self.disk_analyzer.treemap_root = Some(target_dir);
        self.disk_analyzer.treemap_hovered = None;
        cx.notify();
    }

    pub fn disk_treemap_zoom_up(&mut self, cx: &mut Context<Self>) {
        self.disk_double_click.reset();
        let Some(tree) = &self.disk_analyzer.tree else {
            return;
        };
        let cur = self.disk_analyzer.treemap_root.unwrap_or(tree.root);
        if cur != tree.root
            && let Some(parent) = tree.get(cur).and_then(|n| n.parent)
        {
            self.disk_analyzer.treemap_root = Some(parent);
            self.disk_analyzer.treemap_hovered = None;
            cx.notify();
        }
    }

    pub fn register_disk_node_click(&mut self, node_id: NodeId, click_count: usize) -> bool {
        self.disk_double_click
            .register_click(node_id, click_count, false)
    }

    /// The treemap cell under the window position `pos`.
    fn treemap_node_at(&self, pos: Point<Pixels>) -> Option<NodeId> {
        let cache = self.disk_analyzer.treemap_cache.borrow();
        let lx = f32::from(pos.x) - f32::from(cache.origin.x);
        let ly = f32::from(pos.y) - f32::from(cache.origin.y);
        cache.layout.hit_test(lx, ly)
    }

    pub fn handle_disk_treemap_hover(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let hit = self.treemap_node_at(pos);
        if self.disk_analyzer.treemap_hovered != hit {
            self.disk_analyzer.treemap_hovered = hit;
            cx.notify();
        }
    }

    pub fn clear_disk_treemap_hover(&mut self, cx: &mut Context<Self>) {
        if self.disk_analyzer.treemap_hovered.is_some() {
            self.disk_analyzer.treemap_hovered = None;
            cx.notify();
        }
    }

    pub fn handle_disk_treemap_click(
        &mut self,
        pos: Point<Pixels>,
        click_count: usize,
        cx: &mut Context<Self>,
    ) {
        let hit = self.treemap_node_at(pos);
        let Some(nid) = hit else {
            self.disk_double_click.reset();
            return;
        };
        if self.register_disk_node_click(nid, click_count) {
            self.set_disk_treemap_root(nid, cx);
        }
        self.select_disk_node(nid, true, cx);
    }

    pub fn handle_disk_treemap_right_click(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let hit = self.treemap_node_at(pos);
        if let Some(nid) = hit {
            self.open_disk_node_context_menu(nid, pos, cx);
        } else {
            self.disk_treemap_zoom_up(cx);
        }
    }

    pub fn open_disk_node_context_menu(
        &mut self,
        node_id: NodeId,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(tree) = &self.disk_analyzer.tree else {
            return;
        };
        let Some(node) = tree.get(node_id) else {
            return;
        };
        let is_dir = node.is_dir();
        let path = tree.full_path(node_id);
        let root_id = tree.root;
        let current_tm_root = self.disk_analyzer.treemap_root.unwrap_or(root_id);
        let can_zoom_in = is_dir && node_id != current_tm_root;
        let can_zoom_out = current_tm_root != root_id;
        let can_delete = node_id != root_id && path.as_deref().is_some_and(is_deletable_disk_path);

        if self.disk_analyzer.selected_node != Some(node_id) {
            self.select_disk_node(node_id, false, cx);
        }
        self.open_context_menu(
            pos,
            ContextMenuTarget::DiskNode {
                node_id,
                path,
                is_dir,
                can_zoom_in,
                can_zoom_out,
                can_delete,
            },
            cx,
        );
    }

    pub fn show_disk_node_in_pane(
        &mut self,
        id: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tree) = &self.disk_analyzer.tree else {
            return;
        };
        let Some(path) = tree.full_path(id) else {
            return;
        };
        let (location, select) = if tree.get(id).is_some_and(|n| n.is_dir()) {
            (Location::local(path), None)
        } else {
            parent_selecting(&path)
        };
        self.open_tab_with_selection(location, select, window, cx);
    }

    pub fn open_disk_node_item(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tree) = &self.disk_analyzer.tree else {
            return;
        };
        let Some(path) = tree.full_path(id) else {
            return;
        };
        let is_dir = tree.get(id).is_some_and(|n| n.is_dir());
        if is_dir {
            self.show_disk_node_in_pane(id, window, cx);
        } else if let Err(err) = open_item(&path, self.error_reporter()) {
            self.show_toast(err, ToastKind::Error, cx);
        }
    }

    pub fn copy_disk_node_path(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let Some(path) = self
            .disk_analyzer
            .tree
            .as_ref()
            .and_then(|t| t.full_path(id))
        else {
            return;
        };
        self.copy_paths_to_clipboard(&[path], cx);
    }

    pub fn prompt_trash_disk_node(&mut self, id: NodeId, cx: &mut Context<Self>) {
        self.prompt_delete_disk_node(id, false, cx);
    }

    pub fn prompt_permanent_delete_disk_node(&mut self, id: NodeId, cx: &mut Context<Self>) {
        self.prompt_delete_disk_node(id, true, cx);
    }

    /// Asks to confirm deleting `id`; nothing while a delete runs, whose bar stays on screen.
    fn prompt_delete_disk_node(&mut self, id: NodeId, permanent: bool, cx: &mut Context<Self>) {
        let Some(tree) = &self.disk_analyzer.tree else {
            return;
        };
        if self.disk_analyzer.trashing {
            return;
        }
        if id == tree.root {
            return;
        }
        let Some(node) = tree.get(id) else {
            return;
        };
        let Some(path) = tree.full_path(id) else {
            return;
        };
        if !is_deletable_disk_path(&path) {
            self.show_undeletable_disk_path(&path, cx);
            return;
        }
        self.disk_analyzer.confirm_trash = Some(DiskTrashConfirm {
            path,
            name: node.name.to_string(),
            is_dir: node.is_dir(),
            size_bytes: node.logical_size,
            permanent,
        });
        cx.notify();
    }

    fn show_undeletable_disk_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.show_toast(
            format!(
                "{} is a drive or no longer there; it cannot be deleted here.",
                path.display()
            ),
            ToastKind::Error,
            cx,
        );
    }

    pub fn cancel_trash_disk_node(&mut self, cx: &mut Context<Self>) {
        self.disk_analyzer.dismiss_trash_prompt();
        cx.notify();
    }

    pub fn confirm_trash_disk_node(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.disk_analyzer.confirm_trash.clone() else {
            return;
        };
        if self.disk_analyzer.trashing {
            return;
        }
        if !is_deletable_disk_path(&confirm.path) {
            self.disk_analyzer.confirm_trash = None;
            self.show_undeletable_disk_path(&confirm.path, cx);
            return;
        }
        self.disk_analyzer.trashing = true;
        self.spawn_disk_delete(confirm);
        cx.notify();
    }

    /// Trash moves return an undo entry. Permanent deletes report the removed pin paths.
    fn spawn_disk_delete(&self, confirm: DiskTrashConfirm) {
        let tx = self.bg_tx.clone();
        let pins = confirm
            .permanent
            .then(|| self.settings.pinned_folders.clone());
        tokio_runtime().spawn(async move {
            let paths = [confirm.path.clone()];
            let (undo, deleted, result) = tokio::task::spawn_blocking(move || {
                if let Some(pins) = pins {
                    let (deleted, result) = super::file_operations::delete_with_pins(&paths, &pins);
                    (None, deleted, result)
                } else {
                    let (undo, result) = file_manager_ops::trash_with_undo(&paths);
                    (undo, Vec::new(), result)
                }
            })
            .await
            .unwrap_or_else(|e| {
                let error = format!("Delete worker panicked: {e}");
                (None, Vec::new(), Err(error))
            });
            let _ = tx.unbounded_send(BgEvent::Disk(DiskEvent::TrashFinished {
                path: confirm.path,
                name: confirm.name,
                permanent: confirm.permanent,
                undo,
                deleted,
                result,
            }));
        });
    }
}

/// Results of background work.
impl Workspace {
    pub(super) fn apply_disk_scan_event(
        &mut self,
        generation: u64,
        event: DiskScanEvent,
        cx: &mut Context<Self>,
    ) {
        if generation != self.disk_analyzer.scan_generation {
            return;
        }
        match event {
            DiskScanEvent::Progress(prog) => {
                self.disk_analyzer.progress = Some(prog);
                cx.notify();
            }
            DiskScanEvent::Finished { tree, elapsed_ms } => {
                self.prepare_disk_views(generation, tree, elapsed_ms, cx);
            }
            // Every cancel moved to a new generation first (cancel_disk_scan, start_disk_scan),
            // so a cancelled scan is never the current one.
            DiskScanEvent::Cancelled => {}
            DiskScanEvent::Failed(err) => {
                self.disk_analyzer.scanning = false;
                self.disk_analyzer.progress = None;
                self.pair_disk_target_with_tree();
                self.disk_analyzer.error = Some(err.clone());
                self.show_toast(err, ToastKind::Error, cx);
                cx.notify();
            }
        }
    }

    /// Keep the previous tree interactive until all three new lists are ready.
    fn prepare_disk_views(
        &mut self,
        generation: u64,
        tree: Arc<DiskTree>,
        elapsed_ms: u64,
        cx: &mut Context<Self>,
    ) {
        let da = &mut self.disk_analyzer;
        let inputs = da.view_inputs(self.settings.show_hidden_files);
        let deleted = std::mem::take(&mut da.deleted_during_scan);
        let target = da.target.clone();
        let cancel = Arc::clone(&da.cancel);
        let job = tokio_runtime().spawn_blocking(move || {
            (!cancel.load(Ordering::Relaxed))
                .then(|| PreparedScan::build(tree, elapsed_ms, target.as_ref(), deleted, inputs))
        });
        cx.spawn(async move |weak, cx| {
            let result = job.await;
            // Closing the window drops the workspace and its pending results.
            let _ = weak.update(cx, |ws, cx| ws.apply_disk_views(generation, result, cx));
        })
        .detach();
    }

    fn apply_disk_views(
        &mut self,
        generation: u64,
        result: Result<Option<PreparedScan>, tokio::task::JoinError>,
        cx: &mut Context<Self>,
    ) {
        let da = &mut self.disk_analyzer;
        if generation != da.scan_generation {
            return;
        }
        let scan = match result {
            Ok(Some(scan)) => scan,
            Ok(None) => return,
            Err(err) => {
                let failure = DiskScanEvent::Failed(format!("Cannot prepare disk results: {err}"));
                self.apply_disk_scan_event(generation, failure, cx);
                return;
            }
        };
        let inputs = da.view_inputs(self.settings.show_hidden_files);
        if scan.needs_refresh(&inputs, !da.deleted_during_scan.is_empty()) {
            self.prepare_disk_views(generation, scan.tree, scan.elapsed_ms, cx);
            return;
        }
        da.install_scan(scan);
        self.close_disk_node_menu();
        cx.notify();
    }

    /// Closes a menu opened on a row of the tree on screen: its actions name rows by `NodeId`,
    /// which a new tree gives to other items.
    fn close_disk_node_menu(&mut self) {
        if self
            .context_menu
            .as_ref()
            .is_some_and(|menu| matches!(menu.target, ContextMenuTarget::DiskNode { .. }))
        {
            self.context_menu = None;
        }
    }

    /// The tree on screen keeps the target it is a scan of, so its rows are not taken for the
    /// target of a scan that did not finish.
    fn pair_disk_target_with_tree(&mut self) {
        self.disk_analyzer.history_during_scan.clear();
        if self.disk_analyzer.tree.is_some() {
            self.disk_analyzer.target = self.disk_analyzer.tree_target.clone();
        }
    }

    pub(super) fn apply_disk_trash_result(
        &mut self,
        (path, name): (PathBuf, String),
        permanent: bool,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.disk_analyzer.trashing = false;
        self.disk_analyzer.confirm_trash = None;
        // A failed delete may still have taken part of a folder.
        self.disk_analyzer.forget_deleted_items(&path);
        if self.disk_analyzer.scanning {
            self.disk_analyzer.deleted_during_scan.push(path.clone());
        }
        self.rebuild_disk_views(DiskViewChange::Contents);
        if let Some(parent) = path.parent() {
            self.refresh_panes_showing(parent, cx);
        }
        let (msg, kind) = match (result, permanent) {
            (Ok(()), true) => (
                format!("Permanently deleted \"{name}\""),
                ToastKind::Success,
            ),
            (Ok(()), false) => (format!("Moved \"{name}\" to Trash"), ToastKind::Success),
            (Err(err), true) => (
                format!("Failed permanently deleting \"{name}\": {err}"),
                ToastKind::Error,
            ),
            (Err(err), false) => (
                format!("Failed moving \"{name}\" to Trash: {err}"),
                ToastKind::Error,
            ),
        };
        self.show_toast(msg, kind, cx);
        cx.notify();
    }
}
