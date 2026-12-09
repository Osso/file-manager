//! Tabs, pane navigation, and pane controls.

use super::*;

impl Workspace {
    fn create_pane_ui(
        &self,
        tab_id: Uuid,
        side: PaneSide,
        initial_location: &Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneUiState {
        let initial_path = initial_location.display_path();
        let address_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Enter path or Home...");
            state.set_value(initial_path, window, cx);
            state
        });
        let filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter..."));

        let sub_addr = cx.subscribe_in(
            &address_input,
            window,
            move |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let raw = state.read(cx).value().to_string();
                    this.commit_address_input(tab_id, side, &raw, window, cx);
                }
                InputEvent::Blur => {
                    this.cancel_address_edit(tab_id, side, window, cx);
                }
                InputEvent::Change => this.on_address_typed(tab_id, side, cx),
                _ => {}
            },
        );

        let sub_filter = cx.subscribe_in(
            &filter_input,
            window,
            move |this, state, event: &InputEvent, _window, cx| match event {
                InputEvent::Change => {
                    let val = state.read(cx).value().to_string();
                    this.update_pane_filter(tab_id, side, val, cx);
                }
                InputEvent::Blur if state.read(cx).value().is_empty() => {
                    this.close_pane_filter(tab_id, side, cx);
                }
                _ => {}
            },
        );

        PaneUiState {
            scroll_handle: UniformListScrollHandle::new(),
            columns: columns::ColumnsState::default(),
            crumb_scroll: ScrollHandle::new(),
            crumb_pin_end: Cell::new(true),
            crumb_last_path: RefCell::new(String::new()),
            address_input,
            filter_input,
            filter_open: false,
            editing_address: false,
            address_candidates: Vec::new(),
            address_suggestion: None,
            watcher: None,
            _subs: vec![sub_addr, sub_filter],
        }
    }

    pub fn open_new_tab(
        &mut self,
        location: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_tab_with_selection(location, None, window, cx);
    }

    pub(super) fn open_tab_with_selection(
        &mut self,
        location: Location,
        pending_select: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut model = TabModel::new(
            location.clone(),
            self.settings.default_view_mode,
            self.settings.show_hidden_files,
        );
        model.left.group_by = self.settings.default_group_by;
        model.left.pending_select_name = pending_select;
        let tab_id = model.id;
        let left_ui = self.create_pane_ui(tab_id, PaneSide::Left, &location, window, cx);
        self.tabs.push(TabUiState {
            model,
            left_ui,
            right_ui: None,
        });
        self.active_tab_index = self.tabs.len() - 1;
        self.reload_pane_by_id(tab_id, PaneSide::Left, cx);
        self.rebind_watcher(tab_id, PaneSide::Left);
        self.save_session(Some(window));
        cx.notify();
    }

    pub(super) fn restore_tabs_from_session(
        &mut self,
        session: AppSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut panes_to_load: Vec<(Uuid, PaneSide)> = Vec::new();
        for saved in session.tabs {
            let left_loc = saved.left.location;
            let mut model = TabModel::new(
                left_loc.clone(),
                saved.left.view_mode,
                saved.left.show_hidden,
            );
            model.left.sort = saved.left.sort;
            let tab_id = model.id;
            let left_ui = self.create_pane_ui(tab_id, PaneSide::Left, &left_loc, window, cx);
            panes_to_load.push((tab_id, PaneSide::Left));

            let right_ui = if let Some(saved_right) = saved.right {
                let right_loc = saved_right.location;
                let mut r_model = file_manager_core::PaneModel::new(
                    right_loc.clone(),
                    saved_right.view_mode,
                    saved_right.show_hidden,
                );
                r_model.sort = saved_right.sort;
                model.right = Some(r_model);
                model.split_enabled = saved.split_enabled;
                model.active_pane = if saved.split_enabled {
                    saved.active_pane
                } else {
                    PaneSide::Left
                };
                let ui = self.create_pane_ui(tab_id, PaneSide::Right, &right_loc, window, cx);
                if saved.split_enabled {
                    panes_to_load.push((tab_id, PaneSide::Right));
                }
                Some(ui)
            } else {
                None
            };

            self.tabs.push(TabUiState {
                model,
                left_ui,
                right_ui,
            });
        }

        if !self.tabs.is_empty() {
            self.active_tab_index = session.active_tab_index.min(self.tabs.len() - 1);
            let active_tab_id = self.tabs[self.active_tab_index].model.id;
            // Load ONLY the active tab immediately; defer inactive restored tabs until clicked
            // so restoring 10 tabs is just as fast as opening 1.
            for (tab_id, side) in panes_to_load {
                if tab_id == active_tab_id {
                    self.reload_pane_by_id(tab_id, side, cx);
                    self.rebind_watcher(tab_id, side);
                } else {
                    self.deferred_panes.insert((tab_id, side));
                }
            }
        }
    }

    pub(super) fn ensure_active_tab_loaded(&mut self, cx: &mut Context<Self>) {
        let Some((tab_id, split_enabled)) = self
            .active_tab()
            .map(|t| (t.model.id, t.model.split_enabled))
        else {
            return;
        };
        let sides: &[PaneSide] = if split_enabled {
            &[PaneSide::Left, PaneSide::Right]
        } else {
            &[PaneSide::Left]
        };
        for &side in sides {
            if self.deferred_panes.remove(&(tab_id, side)) {
                self.reload_pane_by_id(tab_id, side, cx);
                self.rebind_watcher(tab_id, side);
            }
        }
    }

    pub fn select_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.tabs.len() {
            self.active_tab_index = index;
            self.context_menu = None;
            self.ensure_active_tab_loaded(cx);
            self.sync_preview_for_selection(cx);
            self.save_session(Some(window));
            cx.notify();
        }
    }

    pub fn close_tab_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() <= 1 {
            self.navigate_active_pane(Location::Home, window, cx);
            return;
        }
        if index < self.tabs.len() {
            let removed_id = self.tabs.remove(index).model.id;
            self.deferred_panes.remove(&(removed_id, PaneSide::Left));
            self.deferred_panes.remove(&(removed_id, PaneSide::Right));
            if self.active_tab_index >= self.tabs.len() {
                self.active_tab_index = self.tabs.len() - 1;
            }
            self.context_menu = None;
            self.ensure_active_tab_loaded(cx);
            self.sync_preview_for_selection(cx);
            self.save_session(Some(window));
            cx.notify();
        }
    }

    pub fn toggle_split_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active_tab_index) else {
            return;
        };
        let tab_id = tab.model.id;
        let enabled = tab.model.toggle_split();
        if enabled && tab.right_ui.is_none() {
            let loc = tab.model.pane(PaneSide::Right).location.clone();
            let ui = self.create_pane_ui(tab_id, PaneSide::Right, &loc, window, cx);
            if let Some(tab_mut) = self.tabs.get_mut(self.active_tab_index) {
                tab_mut.right_ui = Some(ui);
            }
            self.reload_pane_by_id(tab_id, PaneSide::Right, cx);
            self.rebind_watcher(tab_id, PaneSide::Right);
        } else if enabled {
            self.ensure_active_tab_loaded(cx);
        }
        self.save_session(Some(window));
        cx.notify();
    }

    pub fn open_in_opposite_pane(
        &mut self,
        location: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(self.active_tab_index) else {
            return;
        };
        let was_split = tab.model.split_enabled;
        let target_side = if was_split {
            tab.model.active_pane.opposite()
        } else {
            PaneSide::Right
        };
        if !was_split {
            self.toggle_split_active_tab(window, cx);
        }
        self.navigate_pane(target_side, location, window, cx);
        self.set_active_pane(target_side, cx);
    }

    pub fn set_active_pane(&mut self, side: PaneSide, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab_mut() {
            let effective = if tab.model.split_enabled {
                side
            } else {
                PaneSide::Left
            };
            if tab.model.active_pane != effective {
                tab.model.active_pane = effective;
                self.sync_preview_for_selection(cx);
                cx.notify();
            }
        }
    }

    pub fn navigate_active_pane(
        &mut self,
        target: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self
            .active_tab()
            .map(|t| t.model.active_pane)
            .unwrap_or(PaneSide::Left);
        self.navigate_pane(side, target, window, cx);
    }

    pub fn navigate_pane(
        &mut self,
        side: PaneSide,
        target: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_collapse_selection = None;
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let tab_id = tab.model.id;
        tab.model.active_pane = side;
        let changed = tab.model.pane_mut(side).navigate_to(target.clone());
        let ui = tab.pane_ui_mut(side);
        ui.editing_address = false;
        let display = target.display_path();
        ui.address_input
            .update(cx, |s, cx| s.set_value(display, window, cx));
        ui.filter_input
            .update(cx, |s, cx| s.set_value("", window, cx));

        if changed {
            self.reload_pane_by_id(tab_id, side, cx);
            self.rebind_watcher(tab_id, side);
            self.save_session(Some(window));
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn go_back(&mut self, side: PaneSide, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let tab_id = tab.model.id;
        if let Some(loc) = tab.model.pane_mut(side).go_back() {
            let display = loc.display_path();
            let ui = tab.pane_ui_mut(side);
            ui.editing_address = false;
            ui.address_input
                .update(cx, |s, cx| s.set_value(display, window, cx));
            ui.filter_input
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.reload_pane_by_id(tab_id, side, cx);
            self.rebind_watcher(tab_id, side);
            self.save_session(Some(window));
            cx.notify();
        }
    }

    pub fn go_forward(&mut self, side: PaneSide, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let tab_id = tab.model.id;
        if let Some(loc) = tab.model.pane_mut(side).go_forward() {
            let display = loc.display_path();
            let ui = tab.pane_ui_mut(side);
            ui.editing_address = false;
            ui.address_input
                .update(cx, |s, cx| s.set_value(display, window, cx));
            ui.filter_input
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.reload_pane_by_id(tab_id, side, cx);
            self.rebind_watcher(tab_id, side);
            self.save_session(Some(window));
            cx.notify();
        }
    }

    pub fn go_up(&mut self, side: PaneSide, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let tab_id = tab.model.id;
        if let Some(loc) = tab.model.pane_mut(side).go_up() {
            let display = loc.display_path();
            let ui = tab.pane_ui_mut(side);
            ui.editing_address = false;
            ui.address_input
                .update(cx, |s, cx| s.set_value(display, window, cx));
            ui.filter_input
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.reload_pane_by_id(tab_id, side, cx);
            self.rebind_watcher(tab_id, side);
            self.save_session(Some(window));
            cx.notify();
        }
    }

    pub fn refresh_pane(&mut self, side: PaneSide, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab_id) = self.active_tab().map(|t| t.model.id) else {
            return;
        };
        let loc = self
            .active_tab()
            .map(|t| t.model.pane(side).location.clone());
        self.invalidate_system_icons(cx);
        match loc {
            Some(Location::Home) => self.refresh_volumes(cx),
            Some(Location::DiskAnalyzer) => self.rescan_disk_analyzer(cx),
            Some(Location::Trash) => self.refresh_trash_items(cx),
            _ => self.reload_pane_by_id(tab_id, side, cx),
        }
    }

    /// Updates `crumb_pin_end` after GPUI's native horizontal scroll listener moves the
    /// breadcrumb viewport so user scrolling leftward isn't overwritten on repaint while returning
    /// to the rightmost end automatically re-pins it for future resizes.
    pub fn unpin_pane_breadcrumbs(&mut self, side: PaneSide) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let ui = tab.pane_ui(side);
        let max_x: f32 = ui.crumb_scroll.max_offset().x.into();
        let curr_x: f32 = ui.crumb_scroll.offset().x.into();
        ui.crumb_pin_end.set(max_x <= 0.5 || curr_x <= -max_x + 0.5);
    }

    /// Scrolls a pane's breadcrumb viewport horizontally when wheel-scrolling over the empty
    /// right-side click zone of the address bar.
    pub fn scroll_pane_breadcrumbs(
        &mut self,
        side: PaneSide,
        ev: &ScrollEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let ui = tab.pane_ui(side);
        let max_x: f32 = ui.crumb_scroll.max_offset().x.into();
        if max_x <= 0.5 {
            return;
        }
        let delta = ev.delta.pixel_delta(window.line_height());
        let raw_x: f32 = delta.x.into();
        let raw_y: f32 = delta.y.into();
        let dx = if raw_x.abs() > 0.01 { raw_x } else { raw_y };
        if dx.abs() <= 0.01 {
            return;
        }
        let curr_x: f32 = ui.crumb_scroll.offset().x.into();
        let (next_x, pinned_end) = compute_breadcrumb_scroll_offset(curr_x, max_x, dx);
        ui.crumb_pin_end.set(pinned_end);
        ui.crumb_scroll.set_offset(Point {
            x: px(next_x),
            y: px(0.),
        });
        cx.stop_propagation();
        cx.notify();
    }

    pub fn begin_edit_address(
        &mut self,
        side: PaneSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        tab.model.active_pane = side;
        let display = tab.model.pane(side).location.display_path();
        let ui = tab.pane_ui_mut(side);
        ui.editing_address = true;
        let input = ui.address_input.clone();
        input.update(cx, |s, cx| {
            s.set_value(display, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        scroll_to_path_end(input, window, cx);
        cx.notify();
    }

    fn commit_address_input(
        &mut self,
        tab_id: Uuid,
        side: PaneSide,
        raw: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            let ui = tab.pane_ui_mut(side);
            ui.editing_address = false;
            ui.address_candidates.clear();
            ui.address_suggestion = None;
        }
        if let Some(mut target) = Location::parse_user_input(raw) {
            if let Some(local) = target.as_local_path() {
                if !local.exists() {
                    self.show_toast(
                        format!("Path not found: {}", local.display()),
                        ToastKind::Error,
                        window,
                        cx,
                    );
                    cx.notify();
                    return;
                }
                if local.is_file() && is_supported_archive(local) {
                    target = Location::archive(local, "");
                }
            }
            self.navigate_pane(side, target, window, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn cancel_address_edit(
        &mut self,
        tab_id: Uuid,
        side: PaneSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            let display = tab.model.pane(side).location.display_path();
            let ui = tab.pane_ui_mut(side);
            if ui.editing_address {
                ui.editing_address = false;
                ui.address_candidates.clear();
                ui.address_suggestion = None;
                ui.address_input
                    .update(cx, |s, cx| s.set_value(display, window, cx));
                cx.notify();
            }
        }
    }

    /// Tab in the address bar: complete the typed directory path like a shell.
    pub fn complete_address(
        &mut self,
        side: PaneSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let ui = tab.pane_ui_mut(side);
        let input = ui.address_input.clone();
        let typed = input.read(cx).value().to_string();
        let completion =
            file_manager_core::complete_directory_path(&typed, dirs::home_dir().as_deref());
        ui.address_candidates = completion.candidates;
        if completion.text != typed {
            self.replace_address_text(side, completion.text, window, cx);
        }
        cx.notify();
    }

    /// Right or End at the end of the address: take the inline suggestion. Otherwise the key
    /// keeps its normal cursor movement.
    pub fn accept_address_suggestion(
        &mut self,
        side: PaneSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let ui = tab.pane_ui(side);
        let input = ui.address_input.read(cx);
        let typed = input.value().to_string();
        match &ui.address_suggestion {
            Some(rest) if input.cursor() == typed.len() => {
                let text = format!("{typed}{rest}");
                self.replace_address_text(side, text, window, cx);
            }
            _ => cx.propagate(),
        }
    }

    fn replace_address_text(
        &mut self,
        side: PaneSide,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let tab_id = tab.model.id;
        let input = tab.pane_ui(side).address_input.clone();
        input.update(cx, |s, cx| s.set_value(text, window, cx));
        scroll_to_path_end(input, window, cx);
        window.dispatch_action(Box::new(MoveToEnd), cx);
        // `set_value` emits no Change event, so refresh the suggestion here.
        self.refresh_address_suggestion(tab_id, side, cx);
    }

    fn on_address_typed(&mut self, tab_id: Uuid, side: PaneSide, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            tab.pane_ui_mut(side).address_candidates.clear();
        }
        self.refresh_address_suggestion(tab_id, side, cx);
    }

    /// Suggests from the pane's visited folders (newest first), then favorites, then the disk.
    fn refresh_address_suggestion(&mut self, tab_id: Uuid, side: PaneSide, cx: &mut Context<Self>) {
        let pinned: Vec<PathBuf> = self.settings.pinned_folders.clone();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        let recent: Vec<String> = tab
            .model
            .pane(side)
            .history_back
            .iter()
            .rev()
            .filter_map(|loc| loc.as_local_path().map(Path::to_path_buf))
            .chain(pinned)
            .map(|path| path.display().to_string())
            .collect();
        let ui = tab.pane_ui_mut(side);
        let typed = ui.address_input.read(cx).value().to_string();
        ui.address_suggestion =
            file_manager_core::suggest_path(&typed, &recent, dirs::home_dir().as_deref());
        cx.notify();
    }

    fn update_pane_filter(
        &mut self,
        tab_id: Uuid,
        side: PaneSide,
        query: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            let pane = tab.model.pane_mut(side);
            if pane.quick_filter != query {
                pane.quick_filter = query;
                pane.rebuild_filter();
                cx.notify();
            }
        }
    }

    pub fn clear_pane_filter(
        &mut self,
        side: PaneSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        tab.model.pane_mut(side).quick_filter.clear();
        tab.model.pane_mut(side).rebuild_filter();
        let ui = tab.pane_ui_mut(side);
        ui.filter_open = false;
        ui.filter_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    fn close_pane_filter(&mut self, tab_id: Uuid, side: PaneSide, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            tab.pane_ui_mut(side).filter_open = false;
            cx.notify();
        }
    }

    pub fn set_pane_view_mode(&mut self, side: PaneSide, mode: ViewMode, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab_mut() {
            let pane = tab.model.pane_mut(side);
            pane.view_mode = mode;
            if !pane.loading {
                pane.select_first_column_entry();
            }
            if mode == ViewMode::Columns
                && let Some(index) = pane.selection.cursor
            {
                tab.pane_ui(side)
                    .scroll_handle
                    .scroll_to_item(index, ScrollStrategy::Nearest);
            }
            self.save_session(None);
            cx.notify();
        }
    }

    pub fn toggle_hidden_for_pane(&mut self, side: PaneSide, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab_mut() {
            let pane = tab.model.pane_mut(side);
            pane.show_hidden = !pane.show_hidden;
            pane.rebuild_filter();
            self.save_session(None);
            cx.notify();
        }
    }

    pub fn toggle_sort_column(
        &mut self,
        side: PaneSide,
        column: SortColumn,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.active_tab_mut() {
            let pane = tab.model.pane_mut(side);
            pane.sort.toggle_column(column);
            pane.resort();
            self.save_session(None);
            cx.notify();
        }
    }

    pub fn open_location_or_file(
        &mut self,
        location: Location,
        is_dir: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_dir || matches!(location, Location::Home) {
            self.navigate_active_pane(location, window, cx);
        } else if let Some(path) = location.as_local_path() {
            if let Some(ref picker) = self.file_picker {
                if !picker.options.directory && !picker.options.save {
                    // Confirms the whole selection, so multi-select pickers return every file.
                    self.confirm_file_picker(window, cx);
                    return;
                }
                if picker.options.save
                    && let Some(ref input) = picker.save_input
                    && let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned())
                {
                    input.update(cx, |s, cx| s.set_value(name, window, cx));
                    cx.notify();
                    return;
                }
            }
            if is_supported_archive(path) {
                self.navigate_active_pane(Location::archive(path, ""), window, cx);
            } else {
                // Run ShellExecuteW off the GPUI UI thread so Win32 COM never pumps nested
                // messages while GPUI holds a mutable App borrow.
                let path_owned = path.to_path_buf();
                let tx = self.bg_tx.clone();
                tokio_runtime().spawn(async move {
                    let result =
                        tokio::task::spawn_blocking(move || open_item(&path_owned).map(|()| None))
                            .await
                            .unwrap_or_else(|e| Err(format!("Failed opening item: {e}")));
                    let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                        result,
                        refresh_side: None,
                    });
                });
            }
        } else if let Location::Archive { archive_path, .. } = location {
            self.toggle_quicklook(cx);
            if self.quicklook_open
                && matches!(
                    &self.preview_payload,
                    PreviewPayload::Unsupported { reason } if reason.starts_with("Encrypted archive")
                )
            {
                self.open_archive_password_prompt(
                    archive_path,
                    ArchivePasswordRetry::Preview,
                    window,
                    cx,
                );
            }
        }
    }

    pub fn set_pane_group_by(&mut self, side: PaneSide, group_by: GroupBy, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab_mut() {
            tab.model.pane_mut(side).set_group_by(group_by);
            cx.notify();
        }
    }

    pub fn cycle_pane_group_by(&mut self, side: PaneSide, cx: &mut Context<Self>) {
        let next = self
            .active_tab()
            .map(|t| match t.model.pane(side).group_by {
                GroupBy::None => GroupBy::Type,
                GroupBy::Type => GroupBy::DateModified,
                GroupBy::DateModified => GroupBy::None,
            })
            .unwrap_or(GroupBy::None);
        self.set_pane_group_by(side, next, cx);
    }
}

/// Computes the next clamped horizontal scroll offset (`-max_x..=0.0`) and whether the
/// breadcrumb bar remains pinned to the rightmost (current folder) end.
pub(super) fn compute_breadcrumb_scroll_offset(curr_x: f32, max_x: f32, dx: f32) -> (f32, bool) {
    if max_x <= 0.5 {
        return (0.0, true);
    }
    let next_x = (curr_x + dx).clamp(-max_x, 0.0);
    (next_x, next_x <= -max_x + 0.5)
}

/// `set_value` scrolls a long value back to its start, and a select-all does not follow the
/// caret. In a narrow address bar this hides the last folders, which matter most, so scroll the
/// view to the end. The input clamps the offset to the text width it measured in its last
/// layout, which is the old text's width on this frame, so the scroll is repeated on the next.
fn scroll_to_path_end(input: Entity<InputState>, window: &mut Window, cx: &mut gpui_kit::App) {
    let end = gpui_kit::point(px(-1_000_000.), px(0.));
    input.update(cx, |s, cx| s.set_scroll_offset(end, cx));
    window.on_next_frame(move |_, cx| {
        input.update(cx, |s, cx| s.set_scroll_offset(end, cx));
    });
}
