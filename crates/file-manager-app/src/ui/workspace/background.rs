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
                side,
                column,
                generation,
                content,
            } => {
                self.apply_column_result(tab_id, pane_id, side, column, generation, content, cx);
            }
            BgEvent::DirectoryLoaded {
                tab_id,
                side,
                generation,
                sort,
                result,
            } => self.apply_directory_loaded((tab_id, side), generation, sort, result, window, cx),
            BgEvent::DirectoryChanged {
                tab_id,
                side,
                directory,
            } => self.reload_changed_directory((tab_id, side), directory, cx),
            BgEvent::StartupFastDataReady {
                known_folders,
                wsl_distros,
                gtk_bookmarks,
                discovered_scripts,
                default_explorer_status,
                service_install_state,
                startup_prewarm_enabled,
            } => {
                self.known_folders = known_folders;
                self.wsl_distros = wsl_distros;
                self.gtk_bookmarks = gtk_bookmarks;
                self.discovered_scripts = discovered_scripts;
                self.default_explorer_status = default_explorer_status;
                self.service_install_state = service_install_state;
                self.settings.start_minimized_with_windows = startup_prewarm_enabled;
                cx.notify();
            }
            BgEvent::StartupVolumesReady(volumes, locked_luks) => {
                self.volumes = volumes;
                self.locked_luks_volumes = locked_luks;
                cx.notify();
            }
            BgEvent::OpenWithAppsLoaded { path, apps } => {
                self.active_modal = Some(ActiveModal::OpenWithPicker { path, apps });
                cx.notify();
            }
            BgEvent::LuksUnlockFinished { device, result } => {
                self.apply_luks_unlock_result(device, result, window, cx)
            }
            BgEvent::TrashLoaded(res) => {
                self.trash_loading = false;
                match res {
                    Ok(items) => {
                        self.trash_items = items;
                        self.trash_error = None;
                    }
                    Err(err) => {
                        self.trash_error = Some(err);
                    }
                }
                cx.notify();
            }
            BgEvent::TrashActionDone { result } => {
                match result {
                    Ok(msg) => self.set_toast_simple(msg, ToastKind::Info, cx),
                    Err(err) => self.set_toast_simple(err, ToastKind::Error, cx),
                }
                self.refresh_trash_items(cx);
            }
            BgEvent::DismissToast(id) => {
                if self.toast.as_ref().is_some_and(|t| t.id == id) {
                    self.toast = None;
                    cx.notify();
                }
            }
            BgEvent::ThumbnailReady {
                generation,
                key,
                image,
            } => {
                if key.icon_fallback && generation != self.system_icon_generation {
                    if let Some(stale) = image {
                        let _ = window.drop_image(stale);
                    }
                    return;
                }
                self.thumbnails.insert(key, image);
                cx.notify();
            }
            BgEvent::SystemIconReady {
                generation,
                key,
                image,
            } => {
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
            BgEvent::FileAssociationsChanged => {
                self.invalidate_system_icons(cx);
            }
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
            } => self.apply_pdf_page_result(generation, location, page_index, result, window, cx),
            BgEvent::VideoNotify { generation, notify } => {
                self.apply_video_notification(generation, notify, window, cx)
            }
            BgEvent::HashesReady {
                generation,
                path,
                result,
            } => {
                if generation == self.hash_generation && self.hash_target.as_ref() == Some(&path) {
                    self.hash_state = match result {
                        Ok(hashes) => HashInspectState::Ready(hashes),
                        Err(err) => HashInspectState::Error(err),
                    };
                    cx.notify();
                }
            }
            BgEvent::LockChecked {
                generation,
                path,
                status,
            } => {
                if generation == self.lock_generation && self.lock_target.as_ref() == Some(&path) {
                    self.lock_status = status;
                    cx.notify();
                }
            }
            BgEvent::ArchiveOpFinished {
                result,
                retry_extract,
            } => self.apply_archive_result(result, retry_extract, window, cx),
            BgEvent::Transfer(xfer_ev) => self.apply_transfer_event(xfer_ev, window, cx),
            BgEvent::NativeShellMenuDone(res) => {
                if let Err(err) = res {
                    self.show_toast(err, ToastKind::Error, window, cx);
                } else {
                    self.refresh_visible_panes(cx);
                }
            }
            BgEvent::ShellOpFinished {
                result,
                refresh_side,
            } => {
                if let Some(side) = refresh_side {
                    self.refresh_pane(side, window, cx);
                }
                match result {
                    Ok(Some(msg)) => self.show_toast(msg, ToastKind::Success, window, cx),
                    Ok(None) => {}
                    Err(err) => self.show_toast(err, ToastKind::Error, window, cx),
                }
            }
            BgEvent::ElevatedTextOpFinished { side, result } => match result {
                Ok((created_path, undo_action)) => {
                    self.undo_history.push(undo_action);
                    let name = created_path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned());
                    if let Some(tab) = self.active_tab_mut() {
                        tab.model.pane_mut(side).pending_select_name = name;
                    }
                    self.refresh_pane(side, window, cx);
                    self.focus_handle.focus(window, cx);
                }
                Err(err) => {
                    self.show_toast(err, ToastKind::Error, window, cx);
                }
            },
            BgEvent::FolderSizesReady {
                tab_id,
                side,
                generation,
                sizes,
            } => self.apply_folder_sizes((tab_id, side), generation, sizes, cx),
            BgEvent::GlobalSearchReady {
                generation,
                outcome,
            } => self.apply_global_search_result(generation, outcome, window, cx),
            BgEvent::ServiceStatusReady {
                install_state,
                live_status,
            } => {
                self.service_install_state = install_state;
                self.service_live_status = live_status;
                cx.notify();
            }
            BgEvent::ServiceActionFinished {
                result,
                install_state,
                live_status,
            } => {
                self.service_busy = false;
                self.service_install_state = install_state;
                self.service_live_status = live_status;
                match result {
                    Ok(msg) => self.show_toast(msg, ToastKind::Success, window, cx),
                    Err(err) => self.show_toast(err, ToastKind::Error, window, cx),
                }
                cx.notify();
            }
            BgEvent::NativeDrop(drop_ev) => {
                self.handle_native_drop_event(drop_ev, window, cx);
            }
            BgEvent::DiskScan { generation, event } => {
                self.apply_disk_scan_event(generation, event, window, cx)
            }
            BgEvent::DiskPickedFolder(res) => match res {
                Ok(Some(folder)) => {
                    self.start_disk_scan(DiskScanTarget::Folder(folder), cx);
                }
                Ok(None) => {}
                Err(err) => {
                    self.show_toast(err, ToastKind::Error, window, cx);
                }
            },
            BgEvent::DiskTrashFinished {
                node_id,
                path,
                name,
                permanent,
                result,
            } => self.apply_disk_trash_result(node_id, (path, name), permanent, result, window, cx),
        }
    }

    fn apply_directory_loaded(
        &mut self,
        (tab_id, side): (Uuid, PaneSide),
        generation: u64,
        sort: SortSpec,
        result: Result<Vec<FileEntry>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut uncached_folders: Vec<PathBuf> = Vec::new();
        let mut archive_password_needed: Option<PathBuf> = None;
        let calc_folders = self.settings.calculate_folder_sizes;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            let pane = tab.model.pane_mut(side);
            if pane.load_generation != generation {
                return;
            }
            let is_local_dir = matches!(pane.location, Location::Local(_));
            match result {
                Ok(mut entries) => {
                    let mut patched_cached_sizes = false;
                    if calc_folders && is_local_dir {
                        for entry in &mut entries {
                            if entry.is_dir()
                                && entry.size.is_none()
                                && let Some(local) = entry.location.as_local_path()
                            {
                                if let Some(&cached) = self.folder_size_cache.get(local) {
                                    entry.size = Some(cached);
                                    patched_cached_sizes = true;
                                } else {
                                    uncached_folders.push(local.to_path_buf());
                                }
                            }
                        }
                    }
                    let had_pending = pane.pending_select_name.is_some();
                    if pane.sort == sort
                        && !(patched_cached_sizes && pane.sort.column == SortColumn::Size)
                    {
                        pane.set_presorted_entries(entries);
                    } else {
                        pane.set_entries(entries);
                    }
                    if (had_pending
                        || pane.view_mode.for_location(&pane.location) == ViewMode::Columns)
                        && let Some(idx) = pane.selection.cursor
                    {
                        tab.scroll_selection_to_item(side, idx, ScrollStrategy::Center);
                    }
                }
                Err(err) => {
                    pane.loading = false;
                    pane.entries.clear();
                    pane.filtered_indices.clear();
                    pane.selection.clear();
                    pane.selected_bytes = 0;
                    if is_archive_password_error(&err)
                        && let Location::Archive { archive_path, .. } = &pane.location
                    {
                        archive_password_needed = Some(archive_path.clone());
                        pane.error = Some(strip_archive_password_prefix(&err).to_string());
                    } else {
                        pane.error = Some(err);
                    }
                }
            }
            self.sync_preview_for_selection(cx);
            if !uncached_folders.is_empty() {
                self.spawn_folder_size_calculation(tab_id, side, generation, uncached_folders);
            }
            if let Some(archive_path) = archive_password_needed {
                self.open_archive_password_prompt(
                    archive_path,
                    ArchivePasswordRetry::BrowsePane(side),
                    window,
                    cx,
                );
            }
            cx.notify();
        }
    }

    fn reload_changed_directory(
        &mut self,
        (tab_id, side): (Uuid, PaneSide),
        directory: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.invalidate_folder_sizes_under(&directory);
        let should_reload = self
            .tabs
            .iter()
            .find(|t| t.model.id == tab_id)
            .is_some_and(|tab| {
                tab.model.pane(side).location.as_local_path() == Some(directory.as_path())
            });
        if should_reload {
            self.reload_pane_by_id(tab_id, side, cx);
        }
    }

    fn apply_luks_unlock_result(
        &mut self,
        device: String,
        result: Result<Option<PathBuf>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(mountpoint) => {
                self.refresh_volumes_async();
                if let Some(path) = mountpoint {
                    self.show_toast(
                        format!("Unlocked and mounted {}", path.display()),
                        ToastKind::Success,
                        window,
                        cx,
                    );
                    self.navigate_active_pane(Location::local(path), window, cx);
                } else {
                    self.show_toast(format!("Unlocked {device}"), ToastKind::Success, window, cx);
                }
            }
            Err(err) => {
                self.show_toast(err, ToastKind::Error, window, cx);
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
            self.preview_payload = payload;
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
        window: &mut Window,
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
                        self.pdf_page_cache.clear();
                    }
                    self.pdf_page_cache
                        .insert(rendered_idx, (image.clone(), page_width, page_height));
                    self.preview_payload = PreviewPayload::Pdf {
                        image,
                        page_index: rendered_idx,
                        page_count,
                        page_width,
                        page_height,
                        loading_page: None,
                    };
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
                    self.show_toast(err, ToastKind::Error, window, cx);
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
                self.invalidate_folder_sizes_under(&target_dir);
                self.refresh_panes_showing(&target_dir, cx);
                if let Some(parent) = target_dir.parent() {
                    self.invalidate_folder_sizes_under(parent);
                    self.refresh_panes_showing(parent, cx);
                }
                self.show_toast(msg, ToastKind::Success, window, cx);
            }
            Err(err) => {
                if is_archive_password_error(&err)
                    && let Some((archive_path, inner_paths, dest_dir)) = retry_extract
                {
                    let clean = strip_archive_password_prefix(&err).to_string();
                    self.show_toast(clean, ToastKind::Info, window, cx);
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
                        window,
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
                self.conflict_queue.push_back(prompt);
                cx.notify();
            }
            TransferEvent::Finished {
                snapshot,
                undo_action,
            } => self.finish_transfer(snapshot, undo_action, window, cx),
        }
    }

    fn finish_transfer(
        &mut self,
        snapshot: TransferSnapshot,
        undo_action: Option<UndoAction>,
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
        let mut stage_to_clean: Option<PathBuf> = None;
        if let Some(job) = self
            .transfers
            .iter_mut()
            .find(|j| j.snapshot.job_id == job_id)
        {
            job.snapshot = snapshot;
            job_sources = job.sources.clone();
            stage_to_clean = job.cleanup_stage_dir.take();
        }
        Self::cleanup_stage_dir_async(stage_to_clean);
        if let Some(undo) = undo_action {
            self.undo_history.push(undo);
        }
        if kind == TransferKind::Move && matches!(status, TransferStatus::Completed) {
            self.cut_paths.clear();
        }
        let mut dirs_to_refresh: Vec<PathBuf> = vec![target_dir.clone()];
        if let Some(parent) = target_dir.parent() {
            dirs_to_refresh.push(parent.to_path_buf());
        }
        self.mark_fresh_disk_sizes(&target_dir);
        if let Some(parent) = target_dir.parent() {
            self.mark_fresh_disk_sizes(parent);
        }
        for src in &job_sources {
            if let Some(name) = src.file_name() {
                let dest_item = target_dir.join(name);
                self.mark_fresh_disk_sizes(&dest_item);
                self.invalidate_folder_sizes_under(&dest_item);
            }
            if let Some(src_parent) = src.parent() {
                self.mark_fresh_disk_sizes(src_parent);
                if !dirs_to_refresh.iter().any(|d| paths_same(d, src_parent)) {
                    dirs_to_refresh.push(src_parent.to_path_buf());
                }
            }
        }
        for dir in &dirs_to_refresh {
            self.invalidate_folder_sizes_under(dir);
            self.refresh_panes_showing(dir, cx);
        }
        if let TransferStatus::Failed(err) = status {
            self.show_toast(err, ToastKind::Error, window, cx);
        }
        if auto_dismiss {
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
        cx.notify();
    }

    fn apply_folder_sizes(
        &mut self,
        (tab_id, side): (Uuid, PaneSide),
        generation: u64,
        sizes: Vec<(PathBuf, u64)>,
        cx: &mut Context<Self>,
    ) {
        if self.folder_size_cache.len() > 20_000 {
            self.folder_size_cache.clear();
        }
        for (path, bytes) in &sizes {
            if !self.is_path_under_active_transfer(path) {
                self.folder_size_cache.insert(path.clone(), *bytes);
            }
        }
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            let pane = tab.model.pane_mut(side);
            if pane.load_generation == generation {
                let size_map: HashMap<&Path, u64> =
                    sizes.iter().map(|(p, b)| (p.as_path(), *b)).collect();
                let mut changed = false;
                for entry in &mut pane.entries {
                    if entry.is_dir()
                        && let Some(local) = entry.location.as_local_path()
                        && let Some(&bytes) = size_map.get(local)
                    {
                        entry.size = Some(bytes);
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
        }
    }

    fn apply_global_search_result(
        &mut self,
        generation: u64,
        outcome: Result<SearchOutcome, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(gs) = self.global_search.as_mut()
            && gs.generation == generation
        {
            gs.searching = false;
            match outcome {
                Ok(res) => {
                    gs.results = res.entries;
                    gs.total_matches = res.total_matches;
                    gs.elapsed_ms = res.elapsed_ms;
                    gs.from_mft = res.from_mft;
                    gs.truncated = res.truncated;
                    gs.selected_idx = 0;
                }
                Err(err) => {
                    gs.results.clear();
                    gs.total_matches = 0;
                    self.show_toast(err, ToastKind::Error, window, cx);
                }
            }
            cx.notify();
        }
    }

    fn apply_disk_scan_event(
        &mut self,
        generation: u64,
        event: DiskScanEvent,
        window: &mut Window,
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
                cx.notify();
            }
            DiskScanEvent::Failed(err) => {
                self.disk_analyzer.scanning = false;
                self.disk_analyzer.progress = None;
                self.disk_analyzer.error = Some(err.clone());
                self.show_toast(err, ToastKind::Error, window, cx);
                cx.notify();
            }
        }
    }

    fn apply_disk_trash_result(
        &mut self,
        node_id: NodeId,
        (path, name): (PathBuf, String),
        permanent: bool,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.disk_analyzer.trashing = false;
        self.disk_analyzer.confirm_trash = None;
        let trash_dest = if cfg!(target_os = "windows") {
            "Recycle Bin"
        } else {
            "Trash"
        };
        match result {
            Ok(()) => {
                if let Some(ref mut tree_arc) = self.disk_analyzer.tree {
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
                    self.mark_fresh_disk_sizes(parent);
                    self.invalidate_folder_sizes_under(parent);
                    self.refresh_panes_showing(parent, cx);
                }
                let msg = if permanent {
                    format!("Permanently deleted \"{name}\"")
                } else {
                    format!("Moved \"{name}\" to {trash_dest}")
                };
                self.show_toast(msg, ToastKind::Success, window, cx);
            }
            Err(err) => {
                let msg = if permanent {
                    format!("Failed permanently deleting \"{name}\": {err}")
                } else {
                    format!("Failed moving \"{name}\" to {trash_dest}: {err}")
                };
                self.show_toast(msg, ToastKind::Error, window, cx);
            }
        }
        cx.notify();
    }
}
