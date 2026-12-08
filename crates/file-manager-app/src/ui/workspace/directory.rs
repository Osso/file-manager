//! Directory loading, folder sizes, and filesystem watchers.

use super::*;

impl Workspace {
    pub(super) fn refresh_panes_showing(&mut self, dir: &Path, cx: &mut Context<Self>) {
        let mut to_reload = Vec::new();
        for tab in &self.tabs {
            for side in [PaneSide::Left, PaneSide::Right] {
                if side == PaneSide::Right && !tab.model.split_enabled {
                    continue;
                }
                if tab
                    .model
                    .pane(side)
                    .location
                    .as_local_path()
                    .is_some_and(|p| paths_same(p, dir))
                {
                    to_reload.push((tab.model.id, side));
                }
            }
        }
        for (tab_id, side) in to_reload {
            self.reload_pane_by_id(tab_id, side, cx);
        }
    }

    pub(super) fn refresh_visible_panes(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let tab_id = tab.model.id;
        let is_split = tab.model.split_enabled;
        self.reload_pane_by_id(tab_id, PaneSide::Left, cx);
        if is_split {
            self.reload_pane_by_id(tab_id, PaneSide::Right, cx);
        }
    }

    pub(super) fn reload_pane_by_id(
        &mut self,
        tab_id: Uuid,
        side: PaneSide,
        cx: &mut Context<Self>,
    ) {
        self.entry_double_click.reset();
        if let Some(prev_cancel) = self.folder_size_cancels.remove(&(tab_id, side)) {
            prev_cancel.store(true, Ordering::Relaxed);
        }
        let use_mft = self.settings.use_mft_service;
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        let pane = tab.model.pane_mut(side);
        pane.load_generation = pane.load_generation.wrapping_add(1);
        let generation = pane.load_generation;
        let location = pane.location.clone();
        let sort = pane.sort;

        if matches!(
            location,
            Location::Home | Location::DiskAnalyzer | Location::Trash
        ) {
            pane.entries.clear();
            pane.filtered_indices.clear();
            pane.details_rows.clear();
            pane.selection.clear();
            pane.selected_bytes = 0;
            pane.loading = false;
            pane.error = None;
            if location == Location::Trash {
                self.refresh_trash_items(cx);
            } else {
                cx.notify();
            }
            return;
        }

        pane.loading = true;
        pane.error = None;
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let loc_clone = location.clone();
            let result = tokio::task::spawn_blocking(move || {
                let mut entries = match &loc_clone {
                    Location::Search { query, scope } => {
                        let cancel = AtomicBool::new(false);
                        execute_search(query, scope, use_mft, 1_000, &cancel).map(|r| r.entries)?
                    }
                    _ => file_manager_vfs::list_location(&loc_clone)?,
                };
                sort_entries(&mut entries, sort);
                Ok(entries)
            })
            .await
            .unwrap_or_else(|e| Err(format!("Directory task panicked: {e}")));
            let _ = tx.unbounded_send(BgEvent::DirectoryLoaded {
                tab_id,
                side,
                generation,
                sort,
                result,
            });
        });
        cx.notify();
    }

    pub(super) fn mark_fresh_disk_sizes(&mut self, path: &Path) {
        let expiry = Instant::now() + Duration::from_secs(5);
        self.fresh_disk_size_dirs.insert(path.to_path_buf(), expiry);
    }

    pub(super) fn is_path_under_active_transfer(&self, path: &Path) -> bool {
        self.transfers.iter().any(|job| {
            !job.snapshot.status.is_terminal()
                && (is_same_or_descendant_path(path, &job.snapshot.target_dir)
                    || is_same_or_descendant_path(&job.snapshot.target_dir, path))
        })
    }

    pub(super) fn spawn_folder_size_calculation(
        &mut self,
        tab_id: Uuid,
        side: PaneSide,
        generation: u64,
        folders: Vec<PathBuf>,
    ) {
        if let Some(prev) = self.folder_size_cancels.remove(&(tab_id, side)) {
            prev.store(true, Ordering::Relaxed);
        }
        let now = Instant::now();
        self.fresh_disk_size_dirs.retain(|_, exp| *exp > now);
        let force_disk = folders.iter().any(|folder| {
            self.is_path_under_active_transfer(folder)
                || self.fresh_disk_size_dirs.keys().any(|fresh| {
                    is_same_or_descendant_path(folder, fresh)
                        || is_same_or_descendant_path(fresh, folder)
                })
        });

        let cancel = Arc::new(AtomicBool::new(false));
        self.folder_size_cancels
            .insert((tab_id, side), Arc::clone(&cancel));
        let use_mft = self.settings.use_mft_service && !force_disk;
        let tx = self.bg_tx.clone();

        tokio_runtime().spawn(async move {
            let sizes = tokio::task::spawn_blocking(move || {
                resolve_folder_sizes(&folders, use_mft, &cancel)
            })
            .await
            .unwrap_or_default();
            if !sizes.is_empty() {
                let _ = tx.unbounded_send(BgEvent::FolderSizesReady {
                    tab_id,
                    side,
                    generation,
                    sizes,
                });
            }
        });
    }

    pub(super) fn invalidate_folder_sizes_under(&mut self, dir: &Path) {
        self.folder_size_cache.retain(|k, _| {
            !is_same_or_descendant_path(k, dir) && !is_same_or_descendant_path(dir, k)
        });
    }

    pub(super) fn rebind_watcher(&mut self, tab_id: Uuid, side: PaneSide) {
        let tx = self.bg_tx.clone();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        let pane = tab.model.pane(side);
        let dir_opt = pane.location.as_local_path().map(|p| p.to_path_buf());
        let ui = tab.pane_ui_mut(side);
        ui.watcher = None;
        let Some(dir) = dir_opt else {
            return;
        };
        if dir.is_dir()
            && let Ok(watcher) = DirectoryWatcher::start(dir, move |ev| {
                let _ = tx.unbounded_send(BgEvent::DirectoryChanged {
                    tab_id,
                    side,
                    directory: ev.directory,
                });
            })
        {
            ui.watcher = Some(watcher);
        }
    }
}
