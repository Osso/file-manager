//! Directory loading, folder sizes, and filesystem watchers.

use super::*;

impl Workspace {
    /// Reloads the panes showing `dir`, which changed: the sizes of it, its folders and its
    /// ancestors are counted again. A restored tab not yet opened loads when it is.
    pub(super) fn refresh_panes_showing(&mut self, dir: &Path, cx: &mut Context<Self>) {
        self.invalidate_folder_sizes_under(dir);
        let to_reload: Vec<Uuid> = self
            .tabs
            .iter()
            .filter(|tab| tab.model.pane.location.as_local_path() == Some(dir))
            .map(|tab| tab.model.id)
            .filter(|id| !self.deferred_panes.contains(id))
            .collect();
        for tab_id in to_reload {
            self.reload_pane_by_id(tab_id, cx);
        }
    }

    /// Reloads the panes on a drive mounted or unmounted at one of `points`, and watches their
    /// folders again: the folder there now is another one, and the old watch has ended.
    pub(super) fn reload_panes_on_mounts(&mut self, points: &[PathBuf], cx: &mut Context<Self>) {
        let on_mount = |path: &Path| points.iter().any(|point| path.starts_with(point));
        let on_mounts: Vec<(Uuid, PathBuf)> = self
            .tabs
            .iter()
            .filter_map(|tab| Some((tab.model.id, watched_dir(&tab.model.pane.location)?)))
            .filter(|(_, dir)| on_mount(dir))
            .collect();
        for (tab_id, dir) in on_mounts {
            // A tab not shown yet loads when it is, with these sizes gone too.
            self.invalidate_folder_sizes_under(&dir);
            if self.deferred_panes.contains(&tab_id) {
                continue;
            }
            self.reload_pane_by_id(tab_id, cx);
            self.rebind_watcher(tab_id, cx);
        }
    }

    /// Reloads the shown pane now, and every other tab when it is next shown.
    pub(super) fn refresh_all_panes(&mut self, cx: &mut Context<Self>) {
        let Some(active_id) = self.active_tab().map(|tab| tab.model.id) else {
            return;
        };
        for tab in self.tabs.iter_mut().filter(|tab| tab.model.id != active_id) {
            // What its running jobs report predates the change: dropped on arrival.
            let pane = &mut tab.model.pane;
            pane.load_generation = pane.load_generation.wrapping_add(1);
            self.deferred_panes.insert(tab.model.id);
        }
        for tab_id in self.deferred_panes.clone() {
            self.cancel_pane_jobs(tab_id);
        }
        self.reload_pane_by_id(active_id, cx);
    }

    pub(super) fn reload_pane_by_id(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        // A pane moved to another folder: a click there does not complete one made before.
        // A refresh of the same folder keeps it, so a double-click survives the refresh.
        if self
            .tabs
            .iter()
            .any(|t| t.model.id == tab_id && t.model.pane.loading)
        {
            self.entry_double_click.reset();
        }
        self.cancel_pane_jobs(tab_id);
        // A pane moved to another folder has no selection yet: QuickLook stops its video and
        // drops the old item instead of keeping it until the listing arrives.
        if self.active_tab().is_some_and(|t| t.model.id == tab_id) {
            self.sync_preview_for_selection(cx);
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        let pane = &mut tab.model.pane;
        pane.load_generation = pane.load_generation.wrapping_add(1);
        let generation = pane.load_generation;
        let location = pane.location.clone();
        let sort = pane.sort;

        if matches!(location, Location::DiskAnalyzer | Location::Trash) {
            pane.clear_listing(None);
            if location == Location::Trash {
                self.refresh_trash_items(cx);
            } else {
                cx.notify();
            }
            return;
        }

        self.listings_in_flight.insert(tab_id, false);
        let tx = self.bg_tx.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        if matches!(location, Location::Search { .. }) {
            self.listing_cancels.insert(tab_id, Arc::clone(&cancel));
        }
        tokio_runtime().spawn(async move {
            let loc_clone = location.clone();
            let result = tokio::task::spawn_blocking(move || {
                let (mut entries, note) = match &loc_clone {
                    Location::Search { query, scope } => {
                        let outcome = execute_search(query, scope, 1_000, &cancel)?;
                        let note = search_listing_note(&outcome);
                        (outcome.entries, note)
                    }
                    _ => (file_manager_vfs::list_location(&loc_clone)?, None),
                };
                sort_entries(&mut entries, sort);
                Ok((entries, note))
            })
            .await
            .unwrap_or_else(|e| Err(format!("Directory task panicked: {e}")));
            let _ = tx.unbounded_send(BgEvent::Listing(ListingEvent::DirectoryLoaded {
                tab_id,
                generation,
                sort,
                result,
            }));
        });
        cx.notify();
    }

    pub(super) fn is_path_under_active_transfer(&self, path: &Path) -> bool {
        self.transfers.iter().any(|job| {
            !job.snapshot.status.is_terminal()
                && (path.starts_with(&job.snapshot.target_dir)
                    || job.snapshot.target_dir.starts_with(path))
        })
    }

    pub(super) fn spawn_folder_size_calculation(
        &mut self,
        tab_id: Uuid,
        generation: u64,
        folders: Vec<PathBuf>,
    ) {
        if let Some(prev) = self.folder_size_cancels.remove(&tab_id) {
            prev.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.folder_size_cancels.insert(tab_id, Arc::clone(&cancel));
        let tx = self.bg_tx.clone();

        tokio_runtime().spawn(async move {
            let sizes =
                match tokio::task::spawn_blocking(move || resolve_folder_sizes(&folders, &cancel))
                    .await
                {
                    Ok(sizes) => sizes,
                    Err(err) => {
                        let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                            result: Err(format!("Folder size worker failed: {err}")),
                            refresh: false,
                        });
                        return;
                    }
                };
            if !sizes.is_empty() {
                let _ = tx.unbounded_send(BgEvent::Listing(ListingEvent::FolderSizesReady {
                    tab_id,
                    generation,
                    sizes,
                }));
            }
        });
    }

    /// Stops the listing and folder-size jobs of the pane of `tab_id`.
    /// Stops the pane's jobs; what they still report is dropped on arrival.
    pub(super) fn cancel_pane_jobs(&mut self, tab_id: Uuid) {
        for jobs in [&mut self.folder_size_cancels, &mut self.listing_cancels] {
            if let Some(cancel) = jobs.remove(&tab_id) {
                cancel.store(true, Ordering::Relaxed);
            }
        }
        self.listings_in_flight.remove(&tab_id);
    }

    /// Reloads the pane, or, when a listing of it is on its way, once that listing is shown. A
    /// reload in between would drop that listing: a folder that changes more often than it is
    /// listed would then never be shown again.
    fn reload_when_listed(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        match self.listings_in_flight.get_mut(&tab_id) {
            Some(changed) => *changed = true,
            None => self.reload_pane_by_id(tab_id, cx),
        }
    }

    pub(super) fn cancel_folder_size_jobs(&mut self) {
        for (_, cancel) in self.folder_size_cancels.drain() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// The cached recursive size of `path`, when one was resolved; the Properties dialog
    /// shows it, or nothing when no size was ever counted.
    pub(crate) fn cached_folder_size(&self, path: &Path) -> Option<FolderSize> {
        self.folder_size_cache.get(path).copied()
    }

    pub(super) fn invalidate_folder_sizes_under(&mut self, dir: &Path) {
        self.folder_size_cache
            .retain(|k, _| !k.starts_with(dir) && !dir.starts_with(k));
    }

    /// Reloads the pane of `tab_id` when the folder its watcher follows has changed. A folder
    /// deleted outside the app leaves the pane in its nearest parent folder that exists.
    pub(super) fn reload_changed_directory(
        &mut self,
        tab_id: Uuid,
        directory: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.invalidate_folder_sizes_under(&directory);
        let Some(location) = self
            .tabs
            .iter()
            .find(|t| t.model.id == tab_id)
            .map(|tab| &tab.model.pane.location)
        else {
            return;
        };
        if watched_dir(location).as_ref() != Some(&directory) {
            return;
        }
        if let Location::Local(path) = location
            && let Some(parent) = nearest_folder_left(path)
        {
            let parent = Location::local(parent);
            let go_up =
                |pane: &mut PaneModel| pane.leave_deleted_folder(parent.clone()).then_some(parent);
            self.step_pane(tab_id, go_up, window, cx);
            self.save_session(Some(window), cx);
        } else if *location == Location::Trash {
            self.refresh_trash_items(cx);
        } else if !self.deferred_panes.contains(&tab_id) {
            // A tab not shown yet loads when it is.
            self.reload_when_listed(tab_id, cx);
            self.watch_again_if_replaced(tab_id, cx);
        }
    }

    /// Watches the pane's folder again when the one at its path was deleted and made again:
    /// the old watch follows the deleted folder and never reports again.
    fn watch_again_if_replaced(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        let replaced = self.tabs.iter().any(|tab| {
            tab.model.id == tab_id
                && tab
                    .ui
                    .watcher
                    .as_ref()
                    .is_some_and(|watcher| !watcher.watches_current_folder())
        });
        if replaced {
            self.rebind_watcher(tab_id, cx);
        }
    }

    pub(super) fn rebind_watcher(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        let tx = self.bg_tx.clone();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        let dir_opt = watched_dir(&tab.model.pane.location);
        let ui = &mut tab.ui;
        ui.watcher = None;
        let Some(dir) = dir_opt else {
            return;
        };
        // A folder that cannot be listed cannot be watched either; its listing shows the error.
        if std::fs::read_dir(&dir).is_err() {
            return;
        }
        match DirectoryWatcher::start(dir, move |ev| {
            let _ = tx.unbounded_send(BgEvent::Listing(ListingEvent::DirectoryChanged {
                tab_id,
                directory: ev.directory,
            }));
        }) {
            Ok(watcher) => ui.watcher = Some(watcher),
            Err(err) => self.show_toast(
                format!("Changes made outside will not show until F5: {err}"),
                ToastKind::Error,
                cx,
            ),
        }
    }
}

/// " of 2345 matches  •  3 folders not fully searched": what a search tab leaves out, to follow
/// the item count.
fn search_listing_note(outcome: &SearchOutcome) -> Option<String> {
    let mut note = String::new();
    if outcome.truncated {
        note.push_str(&format!(" of {} matches", outcome.total_text()));
    }
    if let Some(unreadable) = outcome.unreadable_note() {
        note.push_str(&format!("  •  {unreadable}"));
    }
    (!note.is_empty()).then_some(note)
}

/// The folder a pane's watcher follows.
/// - A folder: itself.
/// - An archive: the folder holding it, so a replaced or deleted archive reloads. The listing
///   is cached by the archive's time, so changes to other files there cost nothing.
/// - The Trash view: the home Trash, changed by this or another window, or another app. Trash
///   folders on other drives, and a home Trash not made yet (nothing ever trashed), are not
///   followed: F5 reloads them.
/// - Search results are a snapshot: F5 searches again.
fn watched_dir(location: &Location) -> Option<PathBuf> {
    match location {
        Location::Local(path) => Some(path.clone()),
        Location::Archive { archive_path, .. } => archive_path.parent().map(Path::to_path_buf),
        Location::Trash => home_trash_info_dir(),
        Location::Search { .. } | Location::DiskAnalyzer => None,
    }
}

/// The nearest parent folder of `path` that exists, when `path` itself no longer does.
fn nearest_folder_left(path: &Path) -> Option<PathBuf> {
    if !matches!(path.try_exists(), Ok(false)) {
        return None;
    }
    path.ancestors()
        .skip(1)
        .find(|p| p.is_dir())
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deleted_folder_leaves_its_nearest_parent_that_exists() {
        let root = std::env::temp_dir().join(format!("fm_folder_left_{}", std::process::id()));
        let shown = root.join("build/out/debug");
        std::fs::create_dir_all(&shown).unwrap();
        assert_eq!(nearest_folder_left(&shown), None);

        std::fs::remove_dir_all(root.join("build/out")).unwrap();
        assert_eq!(nearest_folder_left(&shown), Some(root.join("build")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_search_tab_note_says_what_the_results_leave_out() {
        let outcome = |truncated, unreadable_dirs| SearchOutcome {
            entries: Vec::new(),
            total_matches: 2345,
            elapsed_ms: 0,
            truncated,
            stopped_early: false,
            unreadable_dirs,
        };
        assert_eq!(search_listing_note(&outcome(false, 0)), None);
        let stopped = SearchOutcome {
            stopped_early: true,
            ..outcome(true, 0)
        };
        assert_eq!(
            search_listing_note(&stopped).as_deref(),
            Some(" of 2345+ matches")
        );
        assert_eq!(
            search_listing_note(&outcome(true, 0)).as_deref(),
            Some(" of 2345 matches")
        );
        assert_eq!(
            search_listing_note(&outcome(true, 3)).as_deref(),
            Some(" of 2345 matches  •  3 folders not fully searched")
        );
    }
}
