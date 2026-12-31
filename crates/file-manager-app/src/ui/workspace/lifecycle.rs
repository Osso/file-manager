//! Window construction, lifecycle and external intents.

use super::*;
use gpui_kit::WindowAppearance;

/// Use the same folder check for the first tab and the missing-folder notice.
fn resolve_picker_start(requested: Option<PathBuf>) -> (Location, Option<PathBuf>) {
    match requested {
        Some(dir) if dir.is_dir() => (Location::local(dir), None),
        missing => (Location::home(), missing),
    }
}

fn initial_file(options: &FilePickerOptions, start: &Location) -> Option<Location> {
    if options.save || options.directory {
        return None;
    }
    let name = options.initial_name.as_ref()?;
    Some(Location::local(start.as_local_path()?.join(name)))
}

impl Workspace {
    pub fn new(
        config_load: ConfigLoadResult,
        system_is_dark: bool,
        initial_intent: LaunchIntent,
        initial_session: Option<SavedWindow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ConfigLoadResult {
            settings,
            effective_colors,
            theme_mode_override,
            theme_name: active_theme_name,
            notice: config_notice,
            error: config_error,
            ..
        } = config_load;
        set_linux_icon_theme(&settings.icon_theme);
        let (bg_tx, bg_rx) = unbounded::<BgEvent>();

        spawn_startup_probe(bg_tx.clone());

        let shell_worker = ShellWorker::spawn();
        let (file_picker, explicit_launch, missing_picker_dir) = match initial_intent {
            LaunchIntent::FilePicker(mut opts) => {
                let (start, missing) = resolve_picker_start(opts.initial_dir.take());
                let select = initial_file(&opts, &start);
                let picker = Self::build_file_picker(opts, window, cx);
                (Some(picker), Some((start, select)), missing)
            }
            intent => (None, launch_target(&intent), None),
        };
        let initial_window_geom = initial_session.as_ref().and_then(|s| s.window);

        let window_subs = [
            Self::observe_bounds(window, cx, initial_session.is_some()),
            cx.observe_window_appearance(window, |this, window, cx| {
                let is_dark = matches!(
                    window.appearance(),
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                );
                this.set_system_mode(is_dark, cx);
            }),
        ];
        let disk_analyzer = DiskAnalyzerState::new(window, cx);

        let mut ws = Self {
            focus_handle: cx.focus_handle(),
            modal_focus: cx.focus_handle(),
            sidebar_scroll: ScrollHandle::new(),
            reveal_sidebar_row: Default::default(),
            settings_scrolls: Default::default(),
            quicklook_scroll: ScrollHandle::new(),
            saved_settings: Arc::new(settings.clone()),
            settings,
            effective_colors,
            theme_mode_override,
            active_theme_name,
            config_notice,
            config_error,
            system_is_dark,
            volumes: Vec::new(),
            unmounted_volumes: Vec::new(),
            file_picker,
            known_folders: Vec::new(),
            gtk_bookmarks: Vec::new(),
            trash_items: Vec::new(),
            trash_selection: SelectionSet::default(),
            trash_scroll: ScrollHandle::new(),
            trash_loading: false,
            trash_generation: 0,
            trash_error: None,
            trash_emptying: None,
            tabs: Vec::new(),
            tab_scroll: ScrollHandle::new(),
            active_tab_index: 0,
            context_menu: None,
            active_modal: None,
            pending_open_with: None,
            settings_category: SettingsCategory::Appearance,
            shortcuts_page: None,
            titlebar_drag_armed: false,
            modal_subs: Vec::new(),
            global_search: None,
            global_search_subs: Vec::new(),
            global_search_generation: 0,
            bulk_rename: None,
            bulk_rename_subs: Vec::new(),
            command_palette: None,
            command_palette_subs: Vec::new(),
            folder_size_cache: HashMap::new(),
            folder_size_cancels: HashMap::new(),
            listing_cancels: HashMap::new(),
            listings_in_flight: HashMap::new(),
            volumes_listed: 0,
            quicklook_open: false,
            quicklook_motion: Default::default(),
            pane_motion: Default::default(),
            preview_location: None,
            preview_stamp: PreviewStamp::default(),
            preview_payload: PreviewPayload::Loading,
            preview_generation: 0,
            pdf_zoom: 1.0,
            pdf_page_cache: HashMap::new(),
            video_playback: None,
            video_generation: 0,
            stale_gpu_images: Vec::new(),
            _window_subs: window_subs,
            transfers: Vec::new(),
            archive_job_cancels: HashMap::new(),
            transfer_cursor: None,
            conflict_queue: VecDeque::new(),
            conflict_apply_to_all: false,
            conflict_shown_at: Instant::now(),
            undo_history: UndoHistory::default(),
            shell_worker,
            thumbnails: ThumbnailCache::default(),
            system_icons: SystemIconCache::default(),
            system_icon_generation: 0,
            toasts: Vec::new(),
            toast_seq: 0,
            last_window_geometry: initial_window_geom,
            window_id: window.window_handle().window_id(),
            last_window_title: "File Manager".to_string(),
            marquee: None,
            column_resize: None,
            entry_claimed_mouse_down: false,
            pending_collapse_selection: None,
            drag_copy_held: false,
            entry_double_click: DoubleClickGuard::default(),
            disk_double_click: DoubleClickGuard::default(),
            disk_analyzer,
            deferred_panes: HashSet::new(),
            quit_pending: None,
            unmounts_pending: Vec::new(),
            unmounts_running: HashSet::new(),
            bg_tx,
        };

        forward_bg_events(bg_rx, window, cx);
        regroup_dates_each_midnight(cx);
        ws.open_initial_tabs(explicit_launch, initial_session, window, cx);
        ws.apply_picker_filter(cx);

        if let Some(err) = ws.config_warning() {
            ws.show_toast(err, ToastKind::Error, cx);
        }
        if let Some(dir) = missing_picker_dir {
            ws.show_toast(
                format!("{} is not a folder; showing Home", dir.display()),
                ToastKind::Error,
                cx,
            );
        }
        ws.focus_initial_target(window, cx);
        ws
    }

    fn observe_bounds(
        window: &mut Window,
        cx: &Context<Self>,
        mut restoring: bool,
    ) -> Subscription {
        cx.observe_window_bounds(window, move |this, window, cx| {
            this.capture_window_geometry(window, Some(cx));
            // The first layout uses the requested width. The compositor can assign a
            // narrower one before the restored window appears.
            if std::mem::take(&mut restoring) {
                this.tab_scroll.scroll_to_item(this.active_tab_index);
            }
        })
    }

    /// Opens the first tabs: the saved session's tabs when restoring is on, then the launch
    /// target (a picker's folder, a path given on the command line), else Home when nothing was
    /// restored. A window from a saved session joins the shared session at once.
    fn open_initial_tabs(
        &mut self,
        explicit_launch: Option<(Location, Option<Location>)>,
        initial_session: Option<SavedWindow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened_from_session = initial_session.is_some();
        let restored = if self.settings.restore_tabs_on_startup
            && let Some(session) = initial_session
            && !session.tabs.is_empty()
        {
            self.restore_tabs_from_session(session, window, cx);
            true
        } else {
            false
        };

        if let Some((loc, pending_select)) = explicit_launch {
            self.open_tab_with_selection(loc, pending_select, window, cx);
        } else if !restored {
            self.open_tab_with_selection(Location::home(), None, window, cx);
        }
        if opened_from_session {
            // Into the shared session at once, so this window is kept even if another closes
            // first; the file is written once every saved window is open.
            self.record_session_snapshot(cx);
            if let Err(err) = end_window_restore(cx) {
                self.show_toast(err, ToastKind::Error, cx);
            }
        }
    }

    /// Picker state for `--file-picker` / `--save-picker` runs.
    fn build_file_picker(
        options: FilePickerOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FilePickerState {
        let (filters, active_filter) = resolve_picker_filters(&options);
        let mut picker = FilePickerState {
            filters,
            active_filter,
            options,
            save_input: None,
            save_original: None,
            _subs: Vec::new(),
        };
        if picker.options.save {
            picker.save_original = picker.options.initial_name.take();
            let initial_name = picker
                .save_original
                .as_deref()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "untitled".to_string());
            let (input, sub) = Self::build_save_name_input(initial_name, window, cx);
            picker._subs.push(sub);
            picker.save_input = Some(input);
        }
        picker
    }

    /// The save picker's name field, holding `initial_name`; Enter saves.
    fn build_save_name_input(
        initial_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("File name...");
            st.set_value(initial_name, window, cx);
            st
        });
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            // set_value for a picked file does not emit Change. Typing does, even if the
            // user later edits back to the same displayed text.
            if matches!(ev, InputEvent::Change)
                && let Some(picker) = &mut this.file_picker
            {
                picker.save_original = None;
            }
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.confirm_file_picker(cx);
                // The replace question takes the keys: the name cannot change under it.
                if matches!(this.active_modal, Some(ActiveModal::ConfirmReplace { .. })) {
                    this.focus_handle.focus(window, cx);
                }
            }
        });
        (input, sub)
    }

    /// A save picker starts in its name field with the name selected, so typing replaces it.
    pub(super) fn focus_initial_target(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self
            .file_picker
            .as_ref()
            .and_then(|p| p.save_input.as_ref())
        {
            Some(input) => {
                input.update(cx, |s, cx| s.focus(window, cx));
                window.dispatch_action(Box::new(SelectAll), cx);
            }
            None => self.focus_handle.focus(window, cx),
        }
    }

    fn regroup_by_date(&mut self, cx: &mut Context<Self>) {
        for tab in &mut self.tabs {
            if tab.model.pane.group_by == GroupBy::DateModified {
                tab.model.pane.rebuild_filter();
            }
        }
        cx.notify();
    }

    /// Ctrl+Q: saves the session and quits the application, asking first when transfers
    /// run (see `open_quit_transfers_prompt`).
    pub fn request_app_quit(&mut self, window: Option<&Window>, cx: &mut Context<Self>) {
        // Quitting a picker chooses nothing: the caller must see a cancel.
        if self.file_picker.is_some() {
            self.cancel_file_picker();
        }
        self.save_session(window, cx);
        Self::send_app_command(AppCommand::RequestQuit, cx);
    }

    /// The question for quitting while `running` transfers go: the whole application, or
    /// just this window (its close was vetoed).
    pub(crate) fn open_quit_transfers_prompt(
        &mut self,
        running: usize,
        scope: QuitScope,
        cx: &mut Context<Self>,
    ) {
        self.active_modal = Some(ActiveModal::quit_prompt(
            running,
            scope,
            self.active_modal.take(),
        ));
        cx.notify();
    }

    pub(crate) fn running_transfer_count(&self) -> usize {
        transfers::count_running(&self.transfers)
    }

    pub(crate) fn shows_quit_transfers_prompt(&self) -> bool {
        matches!(
            self.active_modal,
            Some(ActiveModal::ConfirmQuitTransfers { .. })
        )
    }

    pub(crate) fn quit_is_pending(&self) -> bool {
        self.quit_pending.is_some()
    }

    /// Enter at the quit question: stops every job `scope` ends, then the quit waits for
    /// the workers' last word (a cancelled copy removes its `.part` file first).
    pub(crate) fn confirm_quit_transfers(
        &mut self,
        scope: QuitScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.shows_quit_transfers_prompt() {
            return;
        }
        self.close_modal(cx);
        self.quit_pending = Some(scope);
        self.cancel_all_transfers(cx);
        if scope == QuitScope::App {
            Self::send_app_command(AppCommand::CancelTransfersQuit(scope), cx);
        } else {
            self.proceed_with_quit(window, cx);
        }
    }

    /// The confirmed app quit reaches this window: its quit waits here until its own
    /// workers stopped (see [`Workspace::proceed_with_quit`]).
    pub(crate) fn begin_app_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quit_pending = Some(QuitScope::App);
        self.cancel_all_transfers(cx);
        self.proceed_with_quit(window, cx);
    }

    /// The quit `scope` this window waits for, once its transfers all stopped.
    pub(crate) fn proceed_with_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scope) = self.quit_pending else {
            return;
        };
        if self.running_transfer_count() > 0 {
            return;
        }
        self.quit_pending = None;
        match scope {
            QuitScope::App => Self::send_app_command(AppCommand::TryForceQuit, cx),
            QuitScope::Window => self.close_window(window, cx),
        }
    }

    /// Closes this window through the app, so the close runs its usual end (the window
    /// leaves the session; the last one saves it and quits) — `Window::remove_window`
    /// alone skips that.
    pub(crate) fn close_window(&self, window: &Window, cx: &mut Context<Self>) {
        Self::send_app_command(AppCommand::CloseWindow(window.window_handle()), cx);
    }

    /// Sends `command` to the app-level dispatcher, or quits at once without a bus.
    pub(crate) fn send_app_command(command: AppCommand, cx: &mut Context<Self>) {
        if let Some(bus) = cx.try_global::<AppCommandBus>() {
            let _ = bus.tx.unbounded_send(command);
        } else {
            cx.quit();
        }
    }

    /// Handles an external launch intent forwarded over the single-instance socket.
    pub fn handle_external_intent(
        &mut self,
        intent: LaunchIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.activate_window();
        if matches!(intent, LaunchIntent::FilePicker(_)) {
            return;
        }
        let (location, select) = launch_target(&intent).unwrap_or((Location::home(), None));
        self.open_tab_with_selection(location, select, window, cx);
    }
}

/// At each local midnight, regroups the tabs grouped by date: "Today" becomes "Yesterday" while
/// the window stays open, not only at the next reload.
fn regroup_dates_each_midnight(cx: &mut Context<Workspace>) {
    cx.spawn(async move |weak, cx| {
        loop {
            let Some(wait) = file_manager_core::time_until_next_day(&jiff::ZonedDateTime::now())
            else {
                eprintln!("file-manager: no next day to regroup dates at");
                return;
            };
            // A second past midnight, so the regroup sees the new day.
            smol_sleep(wait + Duration::from_secs(1)).await;
            if weak.update(cx, |ws, cx| ws.regroup_by_date(cx)).is_err() {
                return;
            }
        }
    })
    .detach();
}

/// Handles each background result on the UI thread, until the window closes.
fn forward_bg_events(
    mut bg_rx: futures_channel::mpsc::UnboundedReceiver<BgEvent>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    cx.spawn_in(window, async move |weak, cx| {
        while let Some(event) = bg_rx.next().await {
            let alive = weak.update_in(cx, |this, window, cx| {
                this.handle_bg_event(event, window, cx);
            });
            if alive.is_err() {
                break;
            }
        }
    })
    .detach();
}

/// Lists folders, bookmarks and volumes off the UI thread so the first frame paints at
/// once even when network drives or sleeping disks are slow to answer. Then lists the drives
/// again at each mount or unmount (a LUKS unlock included) while the window is open.
fn spawn_startup_probe(tx: UnboundedSender<BgEvent>) {
    std::thread::Builder::new()
        .name("file-manager-startup-probe".to_string())
        .spawn(move || {
            let _ = tx.unbounded_send(BgEvent::StartupFastDataReady {
                known_folders: list_known_folders(),
                gtk_bookmarks: list_gtk_bookmarks(),
            });
            // Opened before the first listing, so a mount in between is not missed.
            watch_volumes(&tx, MountWatcher::open());
        })
        .expect("failed to spawn file-manager-startup-probe thread");
}

/// Lists the drives, then lists them again on every mount change until the window closes.
fn watch_volumes(tx: &UnboundedSender<BgEvent>, watcher: std::io::Result<MountWatcher>) {
    let initial = watcher
        .map_err(|err| format!("/proc/self/mounts: {err}"))
        .and_then(|w| read_mount_ids().map(|ids| (w, ids)));
    if !send_volumes(tx) {
        return;
    }
    let (watcher, mut points) = match initial {
        Ok(opened) => opened,
        Err(err) => return report_mount_watch_stopped(tx, err),
    };
    // The timeout only notices a closed window.
    while !tx.is_closed() {
        match watcher.wait(Duration::from_secs(2)) {
            Ok(true) => match relist_after_mount_change(tx, &mut points) {
                Ok(()) => {}
                Err(Some(err)) => return report_mount_watch_stopped(tx, err),
                Err(None) => return,
            },
            Ok(false) => {}
            Err(err) => return report_mount_watch_stopped(tx, err.to_string()),
        }
    }
}

/// Sends the mounted and the unmounted drives; `false` when the window is gone. Each listing
/// is numbered before it reads the mount table, so a window keeps the newest one.
pub(super) fn send_volumes(tx: &UnboundedSender<BgEvent>) -> bool {
    static LISTINGS_STARTED: AtomicU64 = AtomicU64::new(0);
    let started = LISTINGS_STARTED.fetch_add(1, Ordering::Relaxed) + 1;
    let volumes = list_volumes();
    let unmounted = list_unmounted_volumes();
    tx.unbounded_send(BgEvent::Drive(DriveEvent::VolumesListed {
        started,
        volumes,
        unmounted,
    }))
    .is_ok()
}

/// Tells the window that drives mounted from now on will not show, and why.
fn report_mount_watch_stopped(tx: &UnboundedSender<BgEvent>, err: String) {
    let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
        result: Err(format!("Drives mounted later will not show: {err}")),
        refresh: false,
    });
}

fn read_mount_ids() -> Result<HashMap<PathBuf, u64>, String> {
    std::fs::read("/proc/self/mountinfo")
        .map(|bytes| file_manager_core::mount_table::mount_ids_in(&bytes))
        .map_err(|err| format!("/proc/self/mountinfo: {err}"))
}

/// A new mount at an existing path needs a fresh listing and directory watch too.
fn changed_mounts(
    mut previous: HashMap<PathBuf, u64>,
    current: &HashMap<PathBuf, u64>,
) -> Vec<PathBuf> {
    let mut changed = Vec::new();
    for (path, id) in current {
        if previous.remove(path) != Some(*id) {
            changed.push(path.clone());
        }
    }
    changed.extend(previous.into_keys());
    changed
}

/// After a mount change: sends the mount points that came, went or changed since `points`, which
/// it updates, then lists the drives again (a share that does not answer delays that). `Err(None)` when the window is gone, `Err(Some(reason))`
/// when the mounts can no longer be read.
fn relist_after_mount_change(
    tx: &UnboundedSender<BgEvent>,
    points: &mut HashMap<PathBuf, u64>,
) -> Result<(), Option<String>> {
    let previous = std::mem::replace(points, read_mount_ids().map_err(Some)?);
    let changed = changed_mounts(previous, points);
    tx.unbounded_send(BgEvent::Drive(DriveEvent::MountsChanged(changed)))
        .map_err(|_| None)?;
    if send_volumes(tx) { Ok(()) } else { Err(None) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panes_reload_on_replaced_added_and_removed_mounts_only() {
        let before = HashMap::from([("/".into(), 1), ("/drive".into(), 2), ("/gone".into(), 3)]);
        let after = HashMap::from([("/".into(), 1), ("/drive".into(), 4), ("/new".into(), 5)]);
        let mut changed = changed_mounts(before, &after);
        changed.sort();
        assert_eq!(changed, ["/drive", "/gone", "/new"].map(PathBuf::from));
    }

    #[test]
    fn a_missing_start_folder_is_reported_only_when_the_picker_uses_home_instead() {
        let dir = std::env::temp_dir().join(format!("fm-start-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let present = resolve_picker_start(Some(dir.clone()));
        std::fs::remove_dir(&dir).unwrap();
        assert_eq!(present, (Location::local(&dir), None));
        assert_eq!(
            resolve_picker_start(Some(dir.clone())),
            (Location::home(), Some(dir))
        );
        assert_eq!(resolve_picker_start(None), (Location::home(), None));
    }

    #[test]
    fn only_an_open_file_picker_preselects_the_initial_name() {
        let start = Location::local("/data");
        let mut opts = FilePickerOptions {
            initial_name: Some("sub".into()),
            ..Default::default()
        };
        assert_eq!(
            initial_file(&opts, &start),
            Some(Location::local("/data/sub"))
        );
        opts.directory = true;
        assert_eq!(initial_file(&opts, &start), None);
        opts.directory = false;
        opts.save = true;
        assert_eq!(initial_file(&opts, &start), None);
    }
}
