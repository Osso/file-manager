//! Directory loading, folder sizes, and filesystem watchers.

use super::*;

/// Directories with changed entries, and the parents that display their sizes.
#[derive(Debug, Clone, Default)]
pub struct TransferFolders {
    changed: HashSet<PathBuf>,
    ancestors: HashSet<PathBuf>,
}

impl TransferFolders {
    pub(super) fn new(
        kind: TransferKind,
        target: &Path,
        sources: &[PathBuf],
        undo: Option<&UndoAction>,
    ) -> Self {
        let mut folders = Self::default();
        folders.add(target);
        if kind == TransferKind::Move {
            for parent in sources.iter().filter_map(|path| path.parent()) {
                folders.add(parent);
            }
        }
        // In a merge the worker records individual children, even on a partial failure.
        match undo {
            Some(UndoAction::Copy { created, .. }) => {
                for parent in created.iter().filter_map(|item| item.path.parent()) {
                    folders.add(parent);
                }
            }
            Some(UndoAction::Move {
                pairs,
                merged_folders,
                ..
            }) => {
                let removed = merged_folders.iter().map(|(folder, _)| folder);
                for path in pairs
                    .iter()
                    .flat_map(|(from, to)| [from, to])
                    .chain(removed)
                {
                    if let Some(parent) = path.parent() {
                        folders.add(parent);
                    }
                }
            }
            _ => {}
        }
        folders
    }

    fn add(&mut self, dir: &Path) {
        if self.changed.contains(dir) {
            return;
        }
        self.changed.insert(dir.to_path_buf());
        for parent in dir.ancestors().skip(1) {
            if !self.ancestors.insert(parent.to_path_buf()) {
                break;
            }
        }
    }

    fn needs_reload(&self, dir: &Path, sizes: bool) -> bool {
        self.changed.contains(dir) || (sizes && self.ancestors.contains(dir))
    }

    fn invalidate(&self, cache: &mut HashMap<PathBuf, FolderSize>) {
        cache.retain(|path, _| {
            !self.ancestors.contains(path) && !path.ancestors().any(|p| self.changed.contains(p))
        });
    }
}

impl Workspace {
    pub(super) fn publish_transfer_folders(
        &mut self,
        folders: TransferFolders,
        cx: &mut Context<Self>,
    ) {
        self.refresh_transfer_folders(&folders, cx);
        let command = AppCommand::TransferFinished {
            origin: self.window_id,
            folders,
        };
        if let Some(bus) = cx.try_global::<AppCommandBus>()
            && let Err(err) = bus.tx.unbounded_send(command)
        {
            eprintln!("file-manager: could not notify other windows of a transfer: {err}");
        }
    }

    pub(crate) fn refresh_transfer_folders(
        &mut self,
        folders: &TransferFolders,
        cx: &mut Context<Self>,
    ) {
        folders.invalidate(&mut self.folder_size_cache);
        let sizes = self.settings.calculate_folder_sizes;
        self.reload_local_panes(|dir| folders.needs_reload(dir, sizes), cx);
        self.relist_drives();
    }

    /// Reloads the panes showing `dir`, which changed: the sizes of it, its folders and its
    /// ancestors are counted again. A restored tab not yet opened loads when it is.
    pub(super) fn refresh_panes_showing(&mut self, dir: &Path, cx: &mut Context<Self>) {
        self.invalidate_folder_sizes_under(dir);
        self.reload_local_panes(|path| path == dir, cx);
    }

    fn reload_local_panes(&mut self, matches: impl Fn(&Path) -> bool, cx: &mut Context<Self>) {
        let to_reload: Vec<Uuid> = self
            .tabs
            .iter()
            .filter(|tab| {
                tab.model
                    .pane
                    .location
                    .as_local_path()
                    .is_some_and(&matches)
            })
            .map(|tab| tab.model.id)
            .filter(|id| !self.deferred_panes.contains(id))
            .collect();
        for tab_id in to_reload {
            self.reload_pane_by_id(tab_id, cx);
        }
    }

    /// Reload changed mounts and the local listings that show their metadata or totals.
    pub(super) fn reload_panes_on_mounts(&mut self, points: &[PathBuf], cx: &mut Context<Self>) {
        if points.is_empty() {
            return;
        }
        for point in points {
            self.invalidate_folder_sizes_under(point);
        }
        let sizes = self.settings.calculate_folder_sizes;
        let mut reload = Vec::new();
        for tab in &self.tabs {
            if self.deferred_panes.contains(&tab.model.id) {
                continue;
            }
            let location = &tab.model.pane.location;
            let rebind = watched_dir(location)
                .is_some_and(|dir| points.iter().any(|point| dir.starts_with(point)));
            if rebind || shows_mount_change(location, points, sizes) {
                reload.push((tab.model.id, rebind));
            }
        }
        for (tab_id, rebind) in reload {
            self.reload_pane_by_id(tab_id, cx);
            if rebind {
                self.rebind_watcher(tab_id);
            }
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
        let picker_filter = pane.entry_filter.clone();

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
            let result = tokio::task::spawn_blocking(move || {
                let (mut entries, note) = match &location {
                    Location::Search { query, scope } => {
                        let outcome =
                            execute_search_listing(query, scope, 1_000, &cancel, picker_filter)?;
                        let note = search_listing_note(&outcome);
                        (outcome.entries, note)
                    }
                    _ => (file_manager_vfs::list_location(&location)?, None),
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
                match tokio::task::spawn_blocking(move || resolve_folder_sizes(folders, &cancel))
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

    /// Stops this pane's listing and folder-size jobs. Late results are ignored.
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
        if *location == Location::Trash {
            self.rebind_if_needed(tab_id);
            self.refresh_trash_items(cx);
        } else if self.step_pane(tab_id, leave_missing_folder, window, cx) {
            self.save_session(Some(window), cx);
        } else if !self.deferred_panes.contains(&tab_id) {
            // A tab not shown yet loads when it is.
            self.rebind_if_needed(tab_id);
            self.reload_when_listed(tab_id, cx);
        }
    }

    /// Resume watching the folder itself after replacement or restored access.
    fn rebind_if_needed(&mut self, tab_id: Uuid) {
        let watcher = self
            .tabs
            .iter_mut()
            .find(|tab| tab.model.id == tab_id)
            .and_then(|tab| tab.ui.watcher.take());
        if watcher.is_some() {
            self.start_watch(tab_id, watcher);
        }
    }

    pub(super) fn rebind_watcher(&mut self, tab_id: Uuid) {
        self.start_watch(tab_id, None);
    }

    /// Watches the folder of pane `tab_id`, with `old` when that still works. On a worker: a
    /// share that does not answer must not stop the window.
    fn start_watch(&mut self, tab_id: Uuid, old: Option<DirectoryWatcher>) {
        let tx = self.bg_tx.clone();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        tab.ui.watcher = None;
        tab.ui.watch_ticket += 1;
        let ticket = tab.ui.watch_ticket;
        let Some(dir) = watched_dir(&tab.model.pane.location) else {
            return;
        };
        tokio_runtime().spawn_blocking(move || {
            let changes = tx.clone();
            let watcher = DirectoryWatcher::renew_listing(old, dir, move |ev| {
                let _ = changes.unbounded_send(BgEvent::Listing(ListingEvent::DirectoryChanged {
                    tab_id,
                    directory: ev.directory,
                }));
            });
            let _ = tx.unbounded_send(BgEvent::Listing(ListingEvent::PaneWatched {
                tab_id,
                ticket,
                watcher,
            }));
        });
    }

    pub(super) fn apply_pane_watch(
        &mut self,
        tab_id: Uuid,
        ticket: u64,
        watcher: Result<Option<DirectoryWatcher>, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .tabs
            .iter_mut()
            .find(|t| t.model.id == tab_id && t.ui.watch_ticket == ticket)
        else {
            return;
        };
        match watcher {
            Ok(watcher) => tab.ui.watcher = watcher,
            Err(err) => self.show_toast(
                format!("Changes made outside will not show until F5: {err}"),
                ToastKind::Error,
                cx,
            ),
        }
    }
}

/// " of 2,345 matches  •  3 folders not fully searched": what a search tab leaves out, to follow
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

/// The parent shows the mount entry itself. Higher ancestors show recursive sizes.
fn shows_mount_change(location: &Location, points: &[PathBuf], sizes: bool) -> bool {
    let Location::Local(dir) = location else {
        return false;
    };
    points
        .iter()
        .any(|point| point.parent() == Some(dir.as_path()) || (sizes && point.starts_with(dir)))
}

#[test]
fn mount_changes_affect_parent_entries_and_recursive_totals() {
    let points = [PathBuf::from("/data/media/drive")];
    let shows = |dir: &str, sizes| shows_mount_change(&Location::local(dir), &points, sizes);
    assert!(shows("/data/media", false));
    assert!(shows("/data", true));
    assert!(!shows("/data", false));
    assert!(!shows("/data/media/drive2", true));
}

/// Move up only when the local folder is gone, not when access is denied.
pub(super) fn leave_missing_folder(pane: &mut PaneModel) -> Option<Location> {
    let path = pane.location.as_local_path()?;
    if !matches!(path.try_exists(), Ok(false)) {
        return None;
    }
    let parent = path.ancestors().skip(1).find(|p| p.is_dir())?;
    let parent = Location::local(parent);
    pane.leave_deleted_folder(parent.clone()).then_some(parent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_refreshes_a_merged_branch_and_its_ancestors_but_not_the_source() {
        let root = std::env::temp_dir().join(format!("fm-copy-size-{}", Uuid::new_v4()));
        let target = root.join("to");
        let merged = target.join("sub/child");
        std::fs::create_dir_all(&merged).unwrap();
        let file = merged.join("new.txt");
        std::fs::write(&file, [1; 80]).unwrap();
        let undo = UndoAction::Copy {
            created: vec![file_manager_ops::CopiedItem::record(&file).unwrap()],
            replaced: vec![],
            trashed_copies: vec![],
        };
        std::fs::remove_dir_all(&root).unwrap();
        let folders = TransferFolders::new(
            TransferKind::Copy,
            &target,
            &[root.join("from/sub")],
            Some(&undo),
        );
        assert!(folders.needs_reload(&merged, false));
        assert!(folders.needs_reload(&target.join("sub"), true));
        assert!(folders.needs_reload(&root, true));
        assert!(!folders.needs_reload(&root, false));
        assert!(!folders.needs_reload(&root.join("from"), true));
        assert!(!folders.needs_reload(&target.join("submarine"), true));
    }

    #[test]
    fn move_discards_cached_totals_on_both_sides_but_keeps_unrelated_branches() {
        let sources = [PathBuf::from("/root/sub/child/new.txt")];
        let folders =
            TransferFolders::new(TransferKind::Move, Path::new("/root/else"), &sources, None);
        let paths = [
            "/root",
            "/root/sub",
            "/root/sub/child",
            "/root/else",
            "/root/submarine",
        ];
        let mut cache: HashMap<_, _> = paths
            .map(|path| {
                (
                    PathBuf::from(path),
                    FolderSize {
                        bytes: 20,
                        partial: false,
                    },
                )
            })
            .into();
        folders.invalidate(&mut cache);
        assert_eq!(cache.len(), 1);
        assert!(cache.contains_key(Path::new("/root/submarine")));
        assert!(folders.needs_reload(Path::new("/root"), true));
        assert!(folders.needs_reload(Path::new("/root/sub"), true));
        assert!(folders.needs_reload(Path::new("/root/else"), false));
    }

    #[test]
    fn a_deleted_folder_leaves_its_nearest_parent_that_exists() {
        let root = std::env::temp_dir().join(format!("fm_folder_left_{}", std::process::id()));
        let shown = root.join("build/out/debug");
        std::fs::create_dir_all(&shown).unwrap();
        let mut pane = PaneModel::new(Location::local(&shown), ViewMode::Details, false);

        assert_eq!(leave_missing_folder(&mut pane), None);
        assert_eq!(pane.location, Location::local(&shown));

        std::fs::remove_dir_all(root.join("build/out")).unwrap();
        let surviving = Location::local(root.join("build"));
        assert_eq!(leave_missing_folder(&mut pane), Some(surviving.clone()));
        assert_eq!(pane.location, surviving);
        assert_eq!(pane.go_back(), None);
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
            Some(" of 2,345+ matches")
        );
        assert_eq!(
            search_listing_note(&outcome(true, 0)).as_deref(),
            Some(" of 2,345 matches")
        );
        assert_eq!(
            search_listing_note(&outcome(true, 1_024)).as_deref(),
            Some(" of 2,345 matches  •  1,024 folders not fully searched")
        );
    }
}
