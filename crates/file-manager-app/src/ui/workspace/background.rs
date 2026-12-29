//! Dispatch of background worker results on the UI thread.

use super::*;

mod dispatch;

impl Workspace {
    pub(super) fn handle_bg_event(
        &mut self,
        event: BgEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            BgEvent::Listing(event) => self.handle_listing_event(event, window, cx),
            BgEvent::Drive(event) => self.handle_drive_event(event, window, cx),
            BgEvent::Trash(event) => self.handle_trash_event(event, cx),
            BgEvent::Media(event) => self.handle_media_event(event, window, cx),
            BgEvent::Disk(event) => self.handle_disk_event(event, cx),
            BgEvent::StartupFastDataReady {
                known_folders,
                gtk_bookmarks,
            } => {
                self.known_folders = known_folders;
                self.adopt_gtk_bookmarks(gtk_bookmarks, cx);
                cx.notify();
            }
            BgEvent::OpenWithAppsLoaded { ticket, path, apps } => {
                if self.pending_open_with != Some(ticket) || self.is_modal_blocking() {
                    return;
                }
                self.pending_open_with = None;
                self.active_modal = Some(ActiveModal::OpenWithPicker {
                    path,
                    apps,
                    cursor: 0,
                    scroll: ScrollHandle::new(),
                });
                cx.notify();
            }
            BgEvent::ArchiveOpFinished { job_id, result } => {
                self.finish_archive_job(job_id, result, window, cx);
            }
            BgEvent::ExtractionNeedsPassword {
                job_id,
                message,
                archive_path,
                inner_paths,
                dropped_on,
            } => {
                // The retry gets a new drawer row.
                self.archive_job_cancels.remove(&job_id);
                self.drop_transfers(|job| job.snapshot.job_id != job_id, cx);
                self.proceed_with_quit(window, cx);
                self.proceed_with_unmount(window, cx);
                let retry = ArchivePasswordRetry::Extract {
                    inner_paths,
                    dropped_on,
                };
                self.open_archive_password_prompt(archive_path, message, retry, window, cx);
            }
            BgEvent::Transfer(xfer_ev) => self.apply_transfer_event(xfer_ev, window, cx),
            BgEvent::ShellOpFinished { result, refresh } => {
                self.finish_shell_op(result, refresh, cx)
            }
            BgEvent::LinksCreated {
                dir,
                created,
                result,
            } => self.finish_created_links(&dir, created, result, cx),
            BgEvent::PermanentDeleteFinished { result, deleted } => {
                self.forget_pins_after_deletes(&deleted, cx);
                self.finish_shell_op(result.map(Some), true, cx);
                self.relist_drives();
            }
            BgEvent::TrashFinished { undo, result } => {
                if let Some(undo) = undo {
                    self.record_trash_action(undo, cx);
                }
                self.refresh_pane(cx);
                self.show_result_toast(result, ToastKind::Success, cx);
            }
            BgEvent::GlobalSearchReady {
                generation,
                outcome,
            } => self.apply_global_search_result(generation, outcome, cx),
        }
    }

    /// Only items that moved to the Trash lose their pins. Undo restores the
    /// folders, not the pins.
    fn record_trash_action(&mut self, undo: UndoAction, cx: &mut Context<Self>) {
        if let UndoAction::Trash { items } = &undo {
            self.forget_pins_after_deletes(items.iter().map(|item| &item.path), cx);
        }
        self.undo_history.push(undo);
    }

    /// `result`'s message as a toast of `ok_kind`, or its error as an error toast.
    pub(super) fn show_result_toast(
        &mut self,
        result: Result<String, String>,
        ok_kind: ToastKind,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(msg) => self.show_toast(msg, ok_kind, cx),
            Err(err) => self.show_toast(err, ToastKind::Error, cx),
        }
    }

    /// A list that could not be read keeps the one before, and says why.
    fn apply_volumes_listed(
        &mut self,
        started: u64,
        volumes: Result<Vec<VolumeInfo>, String>,
        unmounted: Result<Vec<UnmountedVolume>, String>,
        cx: &mut Context<Self>,
    ) {
        // Listings run on several threads (the mount watcher, the end of a transfer): one begun
        // before the last applied would bring back a drive unmounted since.
        if started <= self.volumes_listed {
            return;
        }
        self.volumes_listed = started;
        for err in [volumes.as_ref().err(), unmounted.as_ref().err()]
            .into_iter()
            .flatten()
        {
            self.show_toast(err.clone(), ToastKind::Error, cx);
        }
        self.set_volumes(volumes.ok(), unmounted.ok());
        cx.notify();
    }

    fn apply_trash_loaded(
        &mut self,
        generation: u64,
        result: Result<Vec<TrashEntry>, String>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.trash_generation {
            return;
        }
        self.trash_loading = false;
        match result {
            Ok(items) => {
                self.trash_selection =
                    reselect_trash_items(&self.trash_selection, &self.trash_items, &items);
                self.trash_items = items;
                self.trash_error = None;
            }
            Err(err) => self.trash_error = Some(err),
        }
        cx.notify();
    }

    /// Caches a content thumbnail.
    fn apply_thumbnail(
        &mut self,
        key: ThumbnailKey,
        image: Option<Arc<RenderImage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(released) = self.thumbnails.insert(key, image) {
            release_gpu_image(window, released);
        }
        cx.notify();
    }

    /// Caches a themed icon; one from an older icon theme is released instead.
    fn apply_system_icon(
        &mut self,
        generation: u64,
        key: SystemIconKey,
        image: Option<Arc<RenderImage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if generation != self.system_icon_generation {
            if let Some(stale) = image {
                release_gpu_image(window, stale);
            }
            return;
        }
        if let Some(evicted) = self.system_icons.insert(key, image) {
            release_gpu_image(window, evicted);
        }
        cx.notify();
    }

    fn apply_directory_loaded(
        &mut self,
        tab_id: Uuid,
        generation: u64,
        sort: SortSpec,
        result: Result<(Vec<FileEntry>, Option<String>), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let calc_folders = self.settings.calculate_folder_sizes;
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        if tab.model.pane.load_generation != generation {
            return;
        }
        let mut uncached_folders = Vec::new();
        let mut archive_password_needed = None;
        match result {
            Ok((mut entries, note)) => {
                let pane = &mut tab.model.pane;
                pane.listing_note = note;
                let mut patched_cached_sizes = false;
                if calc_folders && matches!(pane.location, Location::Local(_)) {
                    (patched_cached_sizes, uncached_folders) =
                        apply_cached_folder_sizes(&mut entries, &self.folder_size_cache);
                }
                // Sizes from the cache can change a size sort the listing came in.
                let presorted = pane.sort == sort
                    && !(patched_cached_sizes && pane.sort.column == SortColumn::Size);
                show_listed_entries(tab, entries, presorted);
            }
            Err(err) => {
                archive_password_needed = show_listing_error(&mut tab.model.pane, err);
            }
        }
        self.sync_preview_for_selection(cx);
        let is_active = self.active_tab().is_some_and(|tab| tab.model.id == tab_id);
        if let Some((archive_path, message)) = archive_password_needed {
            if !is_active {
                // The prompt retries the active tab: this one loads again, and asks, when shown.
                self.deferred_panes.insert(tab_id);
                return cx.notify();
            }
            let retry = ArchivePasswordRetry::BrowsePane;
            self.open_archive_password_prompt(archive_path, message, retry, window, cx);
        }
        // A queued reload would immediately cancel this listing's size walk.
        if self.listings_in_flight.remove(&tab_id) == Some(true) {
            self.reload_pane_by_id(tab_id, cx);
        } else if !uncached_folders.is_empty() {
            self.spawn_folder_size_calculation(tab_id, generation, uncached_folders);
        }
        cx.notify();
    }

    /// A drive mounted from tab `tab_id` opens there when that tab is still the active one;
    /// after a switch to another tab it only shows in Drives.
    fn apply_mount_result(
        &mut self,
        tab_id: Option<Uuid>,
        result: Result<PathBuf, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(path) => {
                self.show_toast(
                    format!("Mounted {}", path.display()),
                    ToastKind::Success,
                    cx,
                );
                if self.active_tab().map(|t| t.model.id) == tab_id {
                    self.navigate_pane(Location::local(path), window, cx);
                }
            }
            Err(err) => {
                self.show_toast(err, ToastKind::Error, cx);
            }
        }
    }

    fn apply_preview_result(
        &mut self,
        generation: u64,
        location: Location,
        mut payload: PreviewPayload,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if generation == self.preview_generation {
            let mut unlock_archive = None;
            if let PreviewPayload::Unsupported { ref mut reason } = payload
                && is_archive_password_error(reason)
            {
                let clean = strip_archive_password_prefix(reason).to_string();
                payload = PreviewPayload::ArchivePassword {
                    reason: format!("Encrypted archive — {clean}"),
                };
                if self.quicklook_open
                    && let Location::Archive { archive_path, .. } = &location
                {
                    unlock_archive = Some((archive_path.clone(), clean));
                }
            }
            self.cache_pdf_page(&payload);
            self.preview_location = Some(location);
            self.replace_preview_payload(payload);
            if let Some((archive_path, message)) = unlock_archive {
                self.open_archive_password_prompt(
                    archive_path,
                    message,
                    ArchivePasswordRetry::Preview,
                    window,
                    cx,
                );
            }
            cx.notify();
        }
    }

    fn apply_pdf_page_result(
        &mut self,
        generation: u64,
        location: Location,
        page_index: u32,
        result: Result<PreviewPayload, String>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.preview_generation
            || self.preview_location.as_ref() != Some(&location)
        {
            return;
        }
        match result {
            Ok(mut page) => {
                self.cache_pdf_page(&page);
                let PreviewPayload::Pdf {
                    ref mut loading_page,
                    ..
                } = page
                else {
                    return cx.notify();
                };
                // A slow page that lands after a later page turn is only cached. The page asked
                // for is matched, not the one rendered: past the end of a PDF that lost pages,
                // poppler renders the last one, which must still end the wait.
                if self.loading_pdf_page().and_then(|loading| *loading) == Some(page_index) {
                    *loading_page = None;
                    self.replace_preview_payload(page);
                }
            }
            Err(err) => {
                if let Some(loading) = self.loading_pdf_page()
                    && *loading == Some(page_index)
                {
                    *loading = None;
                }
                self.show_toast(err, ToastKind::Error, cx);
            }
        }
        cx.notify();
    }

    /// Keeps a rendered PDF page for turning back to it; at 16 pages the cache starts over.
    fn cache_pdf_page(&mut self, payload: &PreviewPayload) {
        if let PreviewPayload::Pdf {
            image,
            page_index,
            page_width,
            page_height,
            ..
        } = payload
        {
            if self.pdf_page_cache.len() >= 16 {
                self.clear_pdf_page_cache();
            }
            self.pdf_page_cache
                .insert(*page_index, (image.clone(), *page_width, *page_height));
        }
    }

    /// The page the shown PDF waits for (`None`: none), when a PDF is shown.
    pub(super) fn loading_pdf_page(&mut self) -> Option<&mut Option<u32>> {
        match &mut self.preview_payload {
            PreviewPayload::Pdf { loading_page, .. } => Some(loading_page),
            _ => None,
        }
    }

    fn apply_video_notification(
        &mut self,
        generation: u64,
        notify: VideoNotify,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(video) = self.video_playback.as_mut() else {
            return;
        };
        if video.generation != generation {
            return;
        }
        match notify {
            VideoNotify::Ready => {
                video.ready = true;
                cx.notify();
            }
            VideoNotify::FrameReady => {
                if let Some(snap) = video.handle.take_latest_frame() {
                    if let Some(new_img) = raw_bgra_to_render_image(snap.image)
                        && let Some(old) = video.frame.replace(new_img)
                    {
                        release_gpu_image(window, old);
                    }
                    video.set_timing(snap.position_secs, snap.duration_secs, snap.playing);
                    video.native_width = snap.native_width;
                    video.native_height = snap.native_height;
                    video.ready = true;
                    cx.notify();
                }
            }
            VideoNotify::StatusChanged(st) => {
                video.set_timing(st.position_secs, st.duration_secs, st.playing);
                if st.native_width > 0 {
                    video.native_width = st.native_width;
                    video.native_height = st.native_height;
                }
                cx.notify();
            }
            VideoNotify::Error(err) => {
                video.error = Some(err);
                video.playing = false;
                cx.notify();
            }
            VideoNotify::Problem(err) => self.show_toast(err, ToastKind::Error, cx),
        }
    }

    fn apply_folder_sizes(
        &mut self,
        tab_id: Uuid,
        generation: u64,
        sizes: Vec<(PathBuf, FolderSize)>,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.calculate_folder_sizes {
            return;
        }
        // Sizes from a superseded listing may predate a change that reloaded it: not used.
        let Some(tab_index) = self
            .tabs
            .iter()
            .position(|t| t.model.id == tab_id && t.model.pane.load_generation == generation)
        else {
            return;
        };
        let pane = &mut self.tabs[tab_index].model.pane;
        if apply_measured_folder_sizes(&mut pane.entries, &sizes) {
            if pane.sort.column == SortColumn::Size {
                pane.resort();
            } else {
                pane.recompute_selection_bytes();
            }
            cx.notify();
        }
        self.cache_folder_sizes(sizes);
    }

    fn cache_folder_sizes(&mut self, sizes: Vec<(PathBuf, FolderSize)>) {
        if self.folder_size_cache.len() > 20_000 {
            self.folder_size_cache.clear();
        }
        for (path, size) in sizes {
            // A lower bound (an unreadable subfolder) is computed again next time.
            if !size.partial && !self.is_path_under_active_transfer(&path) {
                self.folder_size_cache.insert(path, size);
            }
        }
    }

    fn apply_global_search_result(
        &mut self,
        generation: u64,
        outcome: Result<SearchOutcome, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(gs) = self.global_search.as_mut()
            && gs.generation == generation
        {
            gs.searching = false;
            match outcome {
                Ok(res) => {
                    gs.unreadable_note = res.unreadable_note();
                    gs.total_text = res.total_text();
                    gs.results = res.entries;
                    gs.elapsed_ms = res.elapsed_ms;
                    gs.truncated = res.truncated;
                    gs.selected_idx = 0;
                    gs.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
                }
                Err(err) => {
                    gs.clear_results();
                    self.show_toast(err, ToastKind::Error, cx);
                    if let Some(gs) = self.global_search.as_mut() {
                        gs.error_toast = Some(self.toast_seq);
                    }
                }
            }
            cx.notify();
        }
    }
}

/// The Trash selection after a reload from `old` to `new`: the same items stay selected and the
/// cursor stays on its row (the last one when the list got shorter). Items deleted or restored
/// leave nothing selected, so a held Delete stops instead of emptying the Trash; only the first
/// listing selects its first row.
pub(super) fn reselect_trash_items(
    selection: &SelectionSet,
    old: &[TrashEntry],
    new: &[TrashEntry],
) -> SelectionSet {
    let Some(last) = new.len().checked_sub(1) else {
        return SelectionSet::default();
    };
    let key = |item: &TrashEntry| (item.id.clone(), item.fingerprint);
    let ids: HashSet<_> = selection
        .selected
        .iter()
        .filter_map(|&row| old.get(row))
        .map(key)
        .collect();
    let cursor = selection.cursor.unwrap_or(0).min(last);
    let mut kept = SelectionSet {
        selected: (0..new.len())
            .filter(|&row| ids.contains(&key(&new[row])))
            .collect(),
        anchor: Some(cursor),
        cursor: Some(cursor),
    };
    if old.is_empty() {
        kept.select_only(cursor);
    }
    kept
}

fn apply_measured_folder_sizes(entries: &mut [FileEntry], sizes: &[(PathBuf, FolderSize)]) -> bool {
    let by_path: HashMap<&Path, FolderSize> =
        sizes.iter().map(|(p, s)| (p.as_path(), *s)).collect();
    let mut changed = false;
    for entry in entries.iter_mut().filter(|entry| entry.is_dir()) {
        if let Some(path) = entry.location.as_local_path()
            && let Some(&size) = by_path.get(path)
        {
            set_folder_size(entry, size);
            changed = true;
        }
    }
    changed
}

fn set_folder_size(entry: &mut FileEntry, size: FolderSize) {
    entry.size = Some(size.bytes);
    entry.flags.set(EntryFlags::SIZE_PARTIAL, size.partial);
}

/// Shows a folder's listed `entries` in `tab` (`presorted` when they come in the pane's sort),
/// keeping the cursor in view when the load was to select an item or the view is Columns.
fn show_listed_entries(tab: &mut TabUiState, entries: Vec<FileEntry>, presorted: bool) {
    let pane = &mut tab.model.pane;
    let had_pending = !pane.pending_selection.is_empty();
    if presorted {
        pane.set_presorted_entries(entries);
    } else {
        pane.set_entries(entries);
    }
    if had_pending || pane.view_mode.for_location(&pane.location) == ViewMode::Columns {
        tab.reveal_cursor(ScrollStrategy::Center);
    }
}

/// Empties `pane` with the listing error shown in it. Returns the archive to ask a password
/// for, when the error is that one is needed.
fn show_listing_error(pane: &mut PaneModel, err: String) -> Option<(PathBuf, String)> {
    if is_archive_password_error(&err)
        && let Location::Archive { archive_path, .. } = &pane.location
    {
        let prompt = (
            archive_path.clone(),
            strip_archive_password_prefix(&err).to_owned(),
        );
        pane.clear_listing(Some(prompt.1.clone()));
        return Some(prompt);
    }
    pane.clear_listing(Some(err));
    None
}

/// Fills unknown local folder sizes from `cache`. Returns whether any size was filled and the
/// folders that still need measuring.
fn apply_cached_folder_sizes(
    entries: &mut [FileEntry],
    cache: &HashMap<PathBuf, FolderSize>,
) -> (bool, Vec<PathBuf>) {
    let mut patched = false;
    let mut uncached = Vec::new();
    for entry in entries
        .iter_mut()
        // Not through a link: one to `/` or a network mount would walk all of it.
        .filter(|e| e.is_dir() && !e.is_symlink() && e.size.is_none())
    {
        let Some(local) = entry.location.as_local_path() else {
            continue;
        };
        match cache.get(local) {
            Some(&cached) => {
                set_folder_size(entry, cached);
                patched = true;
            }
            None => uncached.push(local.to_path_buf()),
        }
    }
    (patched, uncached)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_sizes_follow_folder_paths_and_replace_partial_counts() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let folder = root.join("photos");
        let file = root.join("note");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&file, b"abc").unwrap();
        let mut entries = file_manager_vfs::list_location(&Location::local(&root)).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        let size = |bytes, partial| FolderSize { bytes, partial };
        let file_result = [(file, size(42, true))];
        assert!(!apply_measured_folder_sizes(&mut entries, &file_result));
        for size in [size(42, true), size(75, false)] {
            let result = [(folder.clone(), size)];
            assert!(apply_measured_folder_sizes(&mut entries, &result));
            let photos = entries.iter().find(|e| e.name == "photos").unwrap();
            assert_eq!(photos.size, Some(size.bytes));
            assert_eq!(photos.is_size_partial(), size.partial);
        }
        assert_eq!(
            entries.iter().find(|e| e.name == "note").unwrap().size,
            Some(3)
        );
    }
}
