//! Dispatch of background worker results on the UI thread.

use super::*;

impl Workspace {
    pub(super) fn handle_bg_event(
        &mut self,
        event: BgEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            BgEvent::ColumnLoaded {
                tab_id,
                pane_id,
                column,
                generation,
                content,
            } => {
                self.apply_column_result(tab_id, pane_id, column, generation, content, cx);
            }
            BgEvent::ColumnFolderChanged { tab_id, column } => {
                self.reload_column(tab_id, column);
            }
            BgEvent::DirectoryLoaded {
                tab_id,
                generation,
                sort,
                result,
            } => self.apply_directory_loaded(tab_id, generation, sort, result, window, cx),
            BgEvent::DirectoryChanged { tab_id, directory } => {
                self.reload_changed_directory(tab_id, directory, window, cx)
            }
            BgEvent::StartupFastDataReady {
                known_folders,
                gtk_bookmarks,
                discovered_scripts,
            } => {
                self.known_folders = known_folders;
                self.adopt_gtk_bookmarks(gtk_bookmarks, cx);
                self.discovered_scripts = discovered_scripts;
                cx.notify();
            }
            BgEvent::UnmountFinished {
                mount_point,
                moved,
                result,
            } => self.apply_unmount_result(&mount_point, moved, result, window, cx),
            BgEvent::MountsChanged(points) => self.reload_panes_on_mounts(&points, cx),
            BgEvent::VolumesListed(volumes, locked_luks) => {
                self.apply_volumes_listed(volumes, locked_luks, cx)
            }
            BgEvent::OpenWithAppsLoaded { path, apps } => {
                self.active_modal = Some(ActiveModal::OpenWithPicker {
                    path,
                    apps,
                    cursor: 0,
                    scroll: ScrollHandle::new(),
                });
                cx.notify();
            }
            BgEvent::LuksUnlockFinished { tab_id, result } => {
                self.apply_luks_unlock_result(tab_id, result, window, cx)
            }
            BgEvent::TrashLoaded { generation, result } => {
                self.apply_trash_loaded(generation, result, cx)
            }
            BgEvent::TrashEmptyProgress(progress) => {
                self.trash_emptying = Some(progress);
                cx.notify();
            }
            BgEvent::TrashActionDone { result } => {
                self.trash_emptying = None;
                self.show_result_toast(result, ToastKind::Info, cx);
                self.refresh_trash_items(cx);
            }
            BgEvent::ThumbnailReady {
                generation,
                key,
                image,
            } => self.apply_thumbnail(generation, key, image, window, cx),
            BgEvent::SystemIconReady {
                generation,
                key,
                image,
            } => self.apply_system_icon(generation, key, image, window, cx),
            BgEvent::PreviewReady {
                generation,
                location,
                payload,
            } => self.apply_preview_result(generation, location, payload, window, cx),
            BgEvent::PdfPageReady {
                generation,
                location,
                page_index,
                result,
            } => self.apply_pdf_page_result(generation, location, page_index, result, cx),
            BgEvent::VideoNotify { generation, notify } => {
                self.apply_video_notification(generation, notify, window, cx)
            }
            BgEvent::ArchiveOpFinished {
                result,
                retry_extract,
            } => self.apply_archive_result(result, retry_extract, window, cx),
            BgEvent::Transfer(xfer_ev) => self.apply_transfer_event(xfer_ev, window, cx),
            BgEvent::ShellOpFinished { result, refresh } => {
                if refresh {
                    self.refresh_pane(cx);
                }
                match result {
                    Ok(Some(msg)) => self.show_toast(msg, ToastKind::Success, cx),
                    Ok(None) => {}
                    Err(err) => self.show_toast(err, ToastKind::Error, cx),
                }
            }
            BgEvent::TrashFinished { undo, result } => {
                if let Some(undo) = undo {
                    self.undo_history.push(undo);
                }
                self.refresh_pane(cx);
                self.show_result_toast(result, ToastKind::Success, cx);
            }
            BgEvent::FolderSizesReady {
                tab_id,
                generation,
                sizes,
            } => self.apply_folder_sizes(tab_id, generation, sizes, cx),
            BgEvent::GlobalSearchReady {
                generation,
                outcome,
            } => self.apply_global_search_result(generation, outcome, cx),
            BgEvent::DiskScan { generation, event } => {
                self.apply_disk_scan_event(generation, event, cx)
            }
            BgEvent::DiskPickedFolder { generation, res } => match res {
                Ok(Some(_)) if generation != self.disk_analyzer.scan_generation => {}
                Ok(Some(folder)) => self.start_disk_scan(DiskScanTarget::Folder(folder), cx),
                Ok(None) => {}
                Err(err) => self.show_toast(err, ToastKind::Error, cx),
            },
            BgEvent::DiskTrashFinished {
                tree_version,
                node_id,
                path,
                name,
                permanent,
                result,
            } => self.apply_disk_trash_result(
                tree_version,
                node_id,
                (path, name),
                permanent,
                result,
                cx,
            ),
        }
    }

    /// `result`'s message as a toast of `ok_kind`, or its error as an error toast.
    fn show_result_toast(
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
        volumes: Result<Vec<VolumeInfo>, String>,
        locked_luks: Result<Vec<LockedLuksVolume>, String>,
        cx: &mut Context<Self>,
    ) {
        for err in [volumes.as_ref().err(), locked_luks.as_ref().err()]
            .into_iter()
            .flatten()
        {
            self.show_toast(err.clone(), ToastKind::Error, cx);
        }
        self.set_volumes(volumes.ok(), locked_luks.ok());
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

    /// Caches a thumbnail; a themed icon from an older icon theme is released instead.
    fn apply_thumbnail(
        &mut self,
        generation: u64,
        key: ThumbnailKey,
        image: Option<Arc<RenderImage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if key.icon_fallback && generation != self.system_icon_generation {
            if let Some(stale) = image {
                release_gpu_image(window, stale);
            }
            return;
        }
        for released in self.thumbnails.insert(key, image) {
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
        let grid_cols = self.grid_view_columns();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        if tab.model.pane.load_generation != generation {
            return;
        }
        let mut uncached_folders = Vec::new();
        let mut archive_password_needed: Option<PathBuf> = None;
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
                show_listed_entries(tab, entries, presorted, grid_cols);
            }
            Err(err) => {
                archive_password_needed = show_listing_error(&mut tab.model.pane, err);
            }
        }
        self.sync_preview_for_selection(cx);
        if !uncached_folders.is_empty() {
            self.spawn_folder_size_calculation(tab_id, generation, uncached_folders);
        }
        if let Some(archive_path) = archive_password_needed {
            self.open_archive_password_prompt(
                archive_path,
                ArchivePasswordRetry::BrowsePane,
                window,
                cx,
            );
        }
        cx.notify();
    }

    /// A drive unlocked from tab `tab_id` opens there when that tab is still the active one;
    /// after a switch to another tab it only shows in Drives.
    fn apply_luks_unlock_result(
        &mut self,
        tab_id: Option<Uuid>,
        result: Result<PathBuf, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(path) => {
                self.show_toast(
                    format!("Unlocked and mounted {}", path.display()),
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
            let mut unlock_archive: Option<PathBuf> = None;
            if let PreviewPayload::Unsupported { ref mut reason } = payload
                && is_archive_password_error(reason)
            {
                let clean = strip_archive_password_prefix(reason).to_string();
                *reason = format!("Encrypted archive — {clean}");
                if self.quicklook_open
                    && let Location::Archive { archive_path, .. } = &location
                {
                    unlock_archive = Some(archive_path.clone());
                }
            }
            self.cache_pdf_page(&payload);
            self.preview_location = Some(location);
            self.replace_preview_payload(payload);
            if let Some(archive_path) = unlock_archive {
                self.open_archive_password_prompt(
                    archive_path,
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

    fn apply_archive_result(
        &mut self,
        result: Result<(String, PathBuf), String>,
        retry_extract: Option<(PathBuf, Vec<String>, PathBuf)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok((msg, target_dir)) => {
                self.refresh_panes_showing(&target_dir, cx);
                if let Some(parent) = target_dir.parent() {
                    self.refresh_panes_showing(parent, cx);
                }
                self.show_toast(msg, ToastKind::Success, cx);
            }
            Err(err) => {
                if is_archive_password_error(&err)
                    && let Some((archive_path, inner_paths, dest_dir)) = retry_extract
                {
                    let clean = strip_archive_password_prefix(&err).to_string();
                    self.show_toast(clean, ToastKind::Info, cx);
                    self.open_archive_password_prompt(
                        archive_path.clone(),
                        ArchivePasswordRetry::Extract {
                            archive_path,
                            inner_paths,
                            dest_dir,
                        },
                        window,
                        cx,
                    );
                } else {
                    self.show_toast(
                        strip_archive_password_prefix(&err).to_string(),
                        ToastKind::Error,
                        cx,
                    );
                }
            }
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
        if self.folder_size_cache.len() > 20_000 {
            self.folder_size_cache.clear();
        }
        for (path, size) in &sizes {
            // A lower bound (an unreadable subfolder) is computed again next time.
            if !size.partial && !self.is_path_under_active_transfer(path) {
                self.folder_size_cache.insert(path.clone(), *size);
            }
        }
        let pane = &mut self.tabs[tab_index].model.pane;
        let size_map: HashMap<&Path, FolderSize> =
            sizes.iter().map(|(p, s)| (p.as_path(), *s)).collect();
        let mut changed = false;
        for entry in &mut pane.entries {
            if entry.is_dir()
                && let Some(local) = entry.location.as_local_path()
                && let Some(&size) = size_map.get(local)
            {
                set_folder_size(entry, size);
                changed = true;
            }
        }
        if changed {
            if pane.sort.column == SortColumn::Size {
                pane.resort();
            } else {
                pane.recompute_selection_bytes();
            }
            cx.notify();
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
                    gs.results.clear();
                    gs.total_text.clear();
                    gs.unreadable_note = None;
                    self.show_toast(err, ToastKind::Error, cx);
                }
            }
            cx.notify();
        }
    }
}

/// The Trash selection after a reload from `old` to `new`: the same items stay selected; the
/// cursor stays on its row (the last one when the list got shorter) and is selected when
/// nothing else is.
pub(super) fn reselect_trash_items(
    selection: &SelectionSet,
    old: &[TrashEntry],
    new: &[TrashEntry],
) -> SelectionSet {
    let Some(last) = new.len().checked_sub(1) else {
        return SelectionSet::default();
    };
    let ids: HashSet<&std::ffi::OsString> = selection
        .selected
        .iter()
        .filter_map(|&row| old.get(row))
        .map(|item| &item.id)
        .collect();
    let cursor = selection.cursor.unwrap_or(0).min(last);
    let mut kept = SelectionSet {
        selected: (0..new.len())
            .filter(|&row| ids.contains(&new[row].id))
            .collect(),
        anchor: Some(cursor),
        cursor: Some(cursor),
    };
    if kept.selected.is_empty() {
        kept.select_only(cursor);
    }
    kept
}

/// Fills unknown local folder sizes from `cache`. Returns whether any size was filled and the
/// folders that still need measuring.
fn set_folder_size(entry: &mut FileEntry, size: FolderSize) {
    entry.size = Some(size.bytes);
    entry.flags.set(EntryFlags::SIZE_PARTIAL, size.partial);
}

/// Shows a folder's listed `entries` in `tab` (`presorted` when they come in the pane's sort),
/// keeping the cursor in view when the load was to select a name or the view is Columns.
fn show_listed_entries(
    tab: &mut TabUiState,
    entries: Vec<FileEntry>,
    presorted: bool,
    grid_cols: usize,
) {
    let pane = &mut tab.model.pane;
    let had_pending = !pane.pending_select_names.is_empty();
    if presorted {
        pane.set_presorted_entries(entries);
    } else {
        pane.set_entries(entries);
    }
    if (had_pending || pane.view_mode.for_location(&pane.location) == ViewMode::Columns)
        && let Some(idx) = pane.selection.cursor
    {
        tab.scroll_selection_to_item(idx, grid_cols, ScrollStrategy::Center);
    }
}

/// Empties `pane` with the listing error shown in it. Returns the archive to ask a password
/// for, when the error is that one is needed.
fn show_listing_error(pane: &mut PaneModel, err: String) -> Option<PathBuf> {
    let mut archive_password_needed = None;
    let message = if is_archive_password_error(&err)
        && let Location::Archive { archive_path, .. } = &pane.location
    {
        archive_password_needed = Some(archive_path.clone());
        strip_archive_password_prefix(&err).to_string()
    } else {
        err
    };
    pane.clear_listing(Some(message));
    archive_password_needed
}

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
