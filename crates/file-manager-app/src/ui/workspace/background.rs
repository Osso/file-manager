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
                self.reload_changed_directory(tab_id, directory, cx)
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
            BgEvent::LuksUnlockFinished(result) => {
                self.apply_luks_unlock_result(result, window, cx)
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
                self.trash_cursor = self.trash_cursor.min(items.len().saturating_sub(1));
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
                let _ = window.drop_image(stale);
            }
            return;
        }
        for released in self.thumbnails.insert(key, image) {
            let _ = window.drop_image(released);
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
                let _ = window.drop_image(stale);
            }
            return;
        }
        if let Some(evicted) = self.system_icons.insert(key, image) {
            let _ = window.drop_image(evicted);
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

    fn apply_luks_unlock_result(
        &mut self,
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
                self.navigate_pane(Location::local(path), window, cx);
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
            if let PreviewPayload::Pdf {
                ref image,
                page_index,
                page_width,
                page_height,
                ..
            } = payload
            {
                self.pdf_page_cache
                    .insert(page_index, (image.clone(), page_width, page_height));
            }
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
        if generation == self.preview_generation
            && self.preview_location.as_ref() == Some(&location)
        {
            match result {
                Ok(PreviewPayload::Pdf {
                    image,
                    page_index: rendered_idx,
                    page_count,
                    page_width,
                    page_height,
                    ..
                }) => {
                    if self.pdf_page_cache.len() >= 16 {
                        self.clear_pdf_page_cache();
                    }
                    self.pdf_page_cache
                        .insert(rendered_idx, (image.clone(), page_width, page_height));
                    // A slow page that lands after a later page turn is only cached.
                    let requested = match &self.preview_payload {
                        PreviewPayload::Pdf { loading_page, .. } => *loading_page,
                        _ => None,
                    };
                    if requested != Some(rendered_idx) {
                        cx.notify();
                        return;
                    }
                    self.replace_preview_payload(PreviewPayload::Pdf {
                        image,
                        page_index: rendered_idx,
                        page_count,
                        page_width,
                        page_height,
                        loading_page: None,
                    });
                }
                Ok(_) => {}
                Err(err) => {
                    if let PreviewPayload::Pdf {
                        ref mut loading_page,
                        ..
                    } = self.preview_payload
                        && *loading_page == Some(page_index)
                    {
                        *loading_page = None;
                    }
                    self.show_toast(err, ToastKind::Error, cx);
                }
            }
            cx.notify();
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
                        let _ = window.drop_image(old);
                    }
                    if !video.scrubbing {
                        video.position_secs = snap.position_secs;
                    }
                    video.duration_secs = snap.duration_secs;
                    video.playing = snap.playing;
                    video.native_width = snap.native_width;
                    video.native_height = snap.native_height;
                    video.ready = true;
                    cx.notify();
                }
            }
            VideoNotify::StatusChanged(st) => {
                if !video.scrubbing {
                    video.position_secs = st.position_secs;
                }
                video.duration_secs = st.duration_secs;
                video.playing = st.playing;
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

    fn apply_transfer_event(
        &mut self,
        xfer_ev: TransferEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match xfer_ev {
            TransferEvent::Progress(snap) => {
                if let Some(job) = self
                    .transfers
                    .iter_mut()
                    .find(|j| j.snapshot.job_id == snap.job_id)
                {
                    job.snapshot = snap;
                    cx.notify();
                }
            }
            TransferEvent::Conflict(prompt) => {
                self.conflict_apply_to_all = false;
                if self.conflict_queue.is_empty() {
                    self.conflict_shown_at = Instant::now();
                }
                self.conflict_queue.push_back(prompt);
                // Its O / S / K / A keys go to the workspace, wherever focus was (a filter or
                // address field) when the question came.
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
            TransferEvent::Finished {
                snapshot,
                undo_action,
                left_out,
            } => self.finish_transfer(snapshot, undo_action, &left_out, window, cx),
        }
    }

    fn finish_transfer(
        &mut self,
        snapshot: TransferSnapshot,
        undo_action: Option<UndoAction>,
        left_out: &LeftOut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let job_id = snapshot.job_id;
        let target_dir = snapshot.target_dir.clone();
        let status = snapshot.status.clone();
        let kind = snapshot.kind;
        let auto_dismiss = matches!(
            status,
            TransferStatus::Completed | TransferStatus::Cancelled
        );
        let mut job_sources: Vec<PathBuf> = Vec::new();
        if let Some(job) = self
            .transfers
            .iter_mut()
            .find(|j| j.snapshot.job_id == job_id)
        {
            job.snapshot = snapshot;
            job_sources = job.sources.clone();
        }
        if let Some(undo) = undo_action {
            self.undo_history.push(undo);
        }
        if kind == TransferKind::Move {
            // Only what actually moved stops being drawn as cut (the system clipboard was emptied
            // at paste); an unrelated drag-and-drop move leaves the cut marks alone.
            self.cut_paths
                .retain(|path| path.symlink_metadata().is_ok());
        }
        for dir in &dirs_touched_by_transfer(&target_dir, &job_sources) {
            self.refresh_panes_showing(dir, cx);
        }
        self.toast_transfer_outcome(status, left_out, cx);
        if auto_dismiss {
            self.dismiss_transfer_later(job_id, window, cx);
        }
        cx.notify();
    }

    /// One toast shows at a time: a failure also names what was left out before it.
    fn toast_transfer_outcome(
        &mut self,
        status: TransferStatus,
        left_out: &LeftOut,
        cx: &mut Context<Self>,
    ) {
        let left_out_note = left_out_messages(left_out).join(". ");
        if let TransferStatus::Failed(err) = status {
            let message = if left_out_note.is_empty() {
                err
            } else {
                format!("{err}. {left_out_note}")
            };
            self.show_toast(message, ToastKind::Error, cx);
        } else if !left_out_note.is_empty() {
            self.show_toast(left_out_note, ToastKind::Info, cx);
        }
    }

    /// Removes the finished job `job_id` from the transfers panel after 3 s.
    fn dismiss_transfer_later(
        &mut self,
        job_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |weak, cx| {
            smol_sleep(Duration::from_secs(3)).await;
            let _ = weak.update_in(cx, |this, _window, cx| {
                let before = this.transfers.len();
                this.transfers.retain(|j| j.snapshot.job_id != job_id);
                if this.transfers.len() != before {
                    cx.notify();
                }
            });
        })
        .detach();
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

    fn apply_disk_scan_event(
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
                let root_id = tree.root;
                self.disk_analyzer.scanning = false;
                self.disk_analyzer.progress = None;
                self.disk_analyzer.error = None;
                self.disk_analyzer.elapsed_ms = elapsed_ms;
                self.disk_analyzer.tree = Some(tree);
                self.disk_analyzer.tree_target = self.disk_analyzer.target.clone();
                self.disk_analyzer.tree_version = self.disk_analyzer.tree_version.wrapping_add(1);
                self.disk_analyzer.expanded.clear();
                self.disk_analyzer.expanded.insert(root_id);
                self.disk_analyzer.selected_node = Some(root_id);
                self.disk_analyzer.treemap_root = Some(root_id);
                self.disk_analyzer.treemap_hovered = None;
                self.disk_analyzer.list_hovered = None;
                self.disk_analyzer.confirm_trash = None;
                let show_hidden = self.settings.show_hidden_files;
                self.disk_analyzer.rebuild_views(show_hidden);
                cx.notify();
            }
            DiskScanEvent::Cancelled => {
                self.disk_analyzer.scanning = false;
                self.disk_analyzer.progress = None;
                self.pair_disk_target_with_tree();
                cx.notify();
            }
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

    /// The tree on screen keeps the target it is a scan of, so its rows are not taken for the
    /// target of a scan that did not finish.
    fn pair_disk_target_with_tree(&mut self) {
        if self.disk_analyzer.tree.is_some() {
            self.disk_analyzer.target = self.disk_analyzer.tree_target.clone();
        }
    }

    fn apply_disk_trash_result(
        &mut self,
        tree_version: u64,
        node_id: NodeId,
        (path, name): (PathBuf, String),
        permanent: bool,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.disk_analyzer.trashing = false;
        self.disk_analyzer.confirm_trash = None;
        let trash_dest = "Trash";
        match result {
            Ok(()) => {
                // A scan finished since then numbers its nodes anew: `node_id` may be another item.
                if tree_version == self.disk_analyzer.tree_version
                    && let Some(ref mut tree_arc) = self.disk_analyzer.tree
                {
                    let tree_mut = Arc::make_mut(tree_arc);
                    tree_mut.remove_subtree_soft(node_id);
                    self.disk_analyzer.tree_version =
                        self.disk_analyzer.tree_version.wrapping_add(1);
                    if self.disk_analyzer.selected_node == Some(node_id) {
                        self.disk_analyzer.selected_node = Some(tree_mut.root);
                    }
                    if self.disk_analyzer.treemap_root == Some(node_id) {
                        self.disk_analyzer.treemap_root = Some(tree_mut.root);
                    }
                }
                self.disk_analyzer.treemap_hovered = None;
                self.disk_analyzer.list_hovered = None;
                let show_hidden = self.settings.show_hidden_files;
                self.disk_analyzer.rebuild_views(show_hidden);
                if let Some(parent) = path.parent() {
                    self.refresh_panes_showing(parent, cx);
                }
                let msg = if permanent {
                    format!("Permanently deleted \"{name}\"")
                } else {
                    format!("Moved \"{name}\" to {trash_dest}")
                };
                self.show_toast(msg, ToastKind::Success, cx);
            }
            Err(err) => {
                let msg = if permanent {
                    format!("Failed permanently deleting \"{name}\": {err}")
                } else {
                    format!("Failed moving \"{name}\" to {trash_dest}: {err}")
                };
                self.show_toast(msg, ToastKind::Error, cx);
            }
        }
        cx.notify();
    }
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
    let had_pending = pane.pending_select_name.is_some();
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

/// Names what a transfer left where it was (at most three items of each kind by name).
fn left_out_messages(left_out: &LeftOut) -> Vec<String> {
    let named = |paths: &[PathBuf]| {
        const NAMED: usize = 3;
        let mut names: Vec<String> = paths
            .iter()
            .take(NAMED)
            .map(|path| format!("\"{}\"", path.display()))
            .collect();
        if paths.len() > NAMED {
            names.push(format!("and {} more", paths.len() - NAMED));
        }
        names.join(", ")
    };
    let mut messages = Vec::new();
    if !left_out.special.is_empty() {
        messages.push(format!(
            "Left out {} (sockets, FIFOs and devices are not copied): {}",
            crate::theme::count_noun(left_out.special.len(), "special file"),
            named(&left_out.special)
        ));
    }
    if !left_out.type_clashes.is_empty() {
        messages.push(format!(
            "Not replaced, because a folder and a file have the same name: {}",
            named(&left_out.type_clashes)
        ));
    }
    if !left_out.missing.is_empty() {
        messages.push(format!(
            "Not found (moved or deleted since they were chosen): {}",
            named(&left_out.missing)
        ));
    }
    messages
}

/// The folders a transfer changed: the target, its parent, and each source's parent, each once.
fn dirs_touched_by_transfer(target_dir: &Path, sources: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = vec![target_dir.to_path_buf()];
    if let Some(parent) = target_dir.parent() {
        dirs.push(parent.to_path_buf());
    }
    for src in sources {
        if let Some(src_parent) = src.parent()
            && !dirs.iter().any(|d| d == src_parent)
        {
            dirs.push(src_parent.to_path_buf());
        }
    }
    dirs
}
