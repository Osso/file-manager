//! Tabs, pane navigation, and pane controls.

use super::*;

impl Workspace {
    fn create_pane_ui(
        &self,
        tab_id: Uuid,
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
                    this.commit_address_input(tab_id, &raw, window, cx);
                }
                InputEvent::Blur => {
                    this.cancel_address_edit(tab_id, window, cx);
                }
                InputEvent::Change => this.on_address_typed(tab_id, cx),
                _ => {}
            },
        );

        let sub_filter = cx.subscribe_in(
            &filter_input,
            window,
            move |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let val = state.read(cx).value().to_string();
                    this.update_pane_filter(tab_id, val, cx);
                }
                // Ctrl+Enter returns the selection in the picker, from the filter too.
                InputEvent::PressEnter {
                    secondary: true, ..
                } if this.file_picker.is_some() => this.confirm_file_picker(cx),
                InputEvent::PressEnter { .. } => this.focus_first_filter_match(window, cx),
                InputEvent::Blur if state.read(cx).value().is_empty() => {
                    this.close_pane_filter(tab_id, cx);
                }
                _ => {}
            },
        );

        PaneUiState {
            scroll_handle: UniformListScrollHandle::new(),
            grouped_grid: ListState::new(0, ListAlignment::Top, px(400.)),
            grouped_grid_rows: RefCell::default(),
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

    /// Opens `location` in a new tab, showing the tab bar first if it is hidden (an explicit
    /// new tab must be visible).
    pub fn open_new_tab(
        &mut self,
        location: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.show_tabs {
            self.settings.show_tabs = true;
            self.save_settings(cx);
        }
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
        model.pane.group_by = self.settings.default_group_by;
        model.pane.pending_select_name = pending_select;
        let tab_id = model.id;
        let ui = self.create_pane_ui(tab_id, &location, window, cx);
        self.tabs.push(TabUiState { model, ui });
        self.active_tab_index = self.tabs.len() - 1;
        self.reload_pane_by_id(tab_id, cx);
        self.rebind_watcher(tab_id, cx);
        self.save_session(Some(window), cx);
        cx.notify();
    }

    /// Shows `location` with `select` preselected: in a new tab when tabs are shown, otherwise
    /// in the active pane.
    pub fn show_location(
        &mut self,
        location: Location,
        select: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.show_tabs {
            self.open_tab_with_selection(location, select, window, cx);
            return;
        }
        self.navigate_pane_selecting(location, select, window, cx);
    }

    pub(super) fn restore_tabs_from_session(
        &mut self,
        session: SavedWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for saved in session.tabs {
            let mut model =
                TabModel::new(saved.location.clone(), saved.view_mode, saved.show_hidden);
            model.pane.sort = saved.sort;
            let ui = self.create_pane_ui(model.id, &saved.location, window, cx);
            self.tabs.push(TabUiState { model, ui });
        }

        if !self.tabs.is_empty() {
            self.active_tab_index = session.active_tab_index.min(self.tabs.len() - 1);
            // Load ONLY the active tab immediately; defer inactive restored tabs until clicked
            // so restoring 10 tabs is just as fast as opening 1.
            for (idx, tab) in self.tabs.iter().enumerate() {
                if idx != self.active_tab_index {
                    self.deferred_panes.insert(tab.model.id);
                }
            }
            let active_tab_id = self.tabs[self.active_tab_index].model.id;
            self.reload_pane_by_id(active_tab_id, cx);
            self.rebind_watcher(active_tab_id, cx);
        }
    }

    pub(super) fn ensure_active_tab_loaded(&mut self, cx: &mut Context<Self>) {
        let Some(tab_id) = self.active_tab().map(|t| t.model.id) else {
            return;
        };
        if self.deferred_panes.remove(&tab_id) {
            self.reload_pane_by_id(tab_id, cx);
            self.rebind_watcher(tab_id, cx);
        }
    }

    pub fn select_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.tabs.len() {
            self.active_tab_index = index;
            self.context_menu = None;
            self.ensure_active_tab_loaded(cx);
            self.sync_preview_for_selection(cx);
            self.save_session(Some(window), cx);
            cx.notify();
        }
    }

    pub fn close_tab_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() <= 1 {
            self.navigate_pane(Location::home(), window, cx);
            return;
        }
        if index < self.tabs.len() {
            let removed_id = self.tabs.remove(index).model.id;
            self.deferred_panes.remove(&removed_id);
            for cancels in [&mut self.folder_size_cancels, &mut self.listing_cancels] {
                if let Some(cancel) = cancels.remove(&removed_id) {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
            self.active_tab_index =
                active_index_after_close(self.active_tab_index, index, self.tabs.len());
            self.context_menu = None;
            self.ensure_active_tab_loaded(cx);
            self.sync_preview_for_selection(cx);
            self.save_session(Some(window), cx);
            cx.notify();
        }
    }

    pub fn navigate_pane(&mut self, target: Location, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate_pane_selecting(target, None, window, cx);
    }

    /// Shows `target` in the active pane and selects the entry called `select` in it: once it
    /// is listed, or at once when the pane already shows `target`.
    pub fn navigate_pane_selecting(
        &mut self,
        target: Location,
        select: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_collapse_selection = None;
        let grid_cols = self.grid_view_columns();
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let tab_id = tab.model.id;
        let changed = tab.model.pane.navigate_to(target.clone());
        if changed {
            tab.model.pane.pending_select_name = select;
        } else if let Some(name) = select {
            match tab.model.pane.select_name(&name) {
                Some(idx) => tab.scroll_selection_to_item(idx, grid_cols, ScrollStrategy::Center),
                // Still listing this folder: select it when the listing arrives.
                None if tab.model.pane.loading => tab.model.pane.pending_select_name = Some(name),
                None => {}
            }
        }
        let ui = &mut tab.ui;
        ui.editing_address = false;
        let display = target.display_path();
        ui.address_input
            .update(cx, |s, cx| s.set_value(display, window, cx));
        // The filter is cleared with the folder; the same folder keeps it (and its box).
        if changed {
            ui.filter_input
                .update(cx, |s, cx| s.set_value("", window, cx));
        }

        if changed {
            self.reload_pane_by_id(tab_id, cx);
            self.rebind_watcher(tab_id, cx);
            self.save_session(Some(window), cx);
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step_active_pane(PaneModel::go_back, window, cx);
    }

    pub fn go_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step_active_pane(PaneModel::go_forward, window, cx);
    }

    pub fn go_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step_active_pane(PaneModel::go_up, window, cx);
    }

    /// Moves the active pane with `step` (back, forward or up). When it moved, shows the new
    /// path in the address bar, clears the filter, and reloads and watches the new folder.
    fn step_active_pane(
        &mut self,
        step: fn(&mut PaneModel) -> Option<Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let tab_id = tab.model.id;
        if let Some(loc) = step(&mut tab.model.pane) {
            let display = loc.display_path();
            let ui = &mut tab.ui;
            ui.editing_address = false;
            ui.address_input
                .update(cx, |s, cx| s.set_value(display, window, cx));
            ui.filter_input
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.reload_pane_by_id(tab_id, cx);
            self.rebind_watcher(tab_id, cx);
            self.save_session(Some(window), cx);
            cx.notify();
        }
    }

    pub fn refresh_pane(&mut self, cx: &mut Context<Self>) {
        let Some(tab_id) = self.active_tab().map(|t| t.model.id) else {
            return;
        };
        let loc = self.active_tab().map(|t| t.model.pane.location.clone());
        self.invalidate_system_icons(cx);
        match loc {
            Some(Location::DiskAnalyzer) => self.rescan_disk_analyzer(cx),
            Some(Location::Trash) => self.refresh_trash_items(cx),
            Some(Location::Local(dir)) => {
                // A refresh is complete: sizes are counted again, and a folder deleted and
                // made again (or missing when opened) gets its change watch back.
                self.invalidate_folder_sizes_under(&dir);
                self.rebind_watcher(tab_id, cx);
                self.reload_pane_by_id(tab_id, cx);
            }
            _ => self.reload_pane_by_id(tab_id, cx),
        }
    }

    /// Updates `crumb_pin_end` after GPUI's native horizontal scroll listener moves the
    /// breadcrumb viewport so user scrolling leftward isn't overwritten on repaint while returning
    /// to the rightmost end automatically re-pins it for future resizes.
    pub fn unpin_pane_breadcrumbs(&mut self) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let ui = &tab.ui;
        let max_x: f32 = ui.crumb_scroll.max_offset().x.into();
        let curr_x: f32 = ui.crumb_scroll.offset().x.into();
        ui.crumb_pin_end.set(max_x <= 0.5 || curr_x <= -max_x + 0.5);
    }

    /// Scrolls a pane's breadcrumb viewport horizontally when wheel-scrolling over the empty
    /// right-side click zone of the address bar.
    pub fn scroll_pane_breadcrumbs(
        &mut self,
        ev: &ScrollEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let ui = &tab.ui;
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

    pub fn begin_edit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let display = tab.model.pane.location.display_path();
        let ui = &mut tab.ui;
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
        raw: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            let ui = &mut tab.ui;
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
                        cx,
                    );
                    cx.notify();
                    return;
                }
                if local.is_file() && is_supported_archive(local) {
                    target = Location::archive(local, "");
                }
            }
            self.navigate_pane(target, window, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn cancel_address_edit(
        &mut self,
        tab_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            let display = tab.model.pane.location.display_path();
            let ui = &mut tab.ui;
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
    pub fn complete_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let ui = &mut tab.ui;
        let input = ui.address_input.clone();
        let typed = input.read(cx).value().to_string();
        let completion =
            file_manager_core::complete_directory_path(&typed, dirs::home_dir().as_deref());
        ui.address_candidates = completion.candidates;
        if completion.text != typed {
            self.replace_address_text(completion.text, window, cx);
        }
        cx.notify();
    }

    /// Right or End at the end of the address: take the inline suggestion. Otherwise the key
    /// keeps its normal cursor movement.
    pub fn accept_address_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let ui = &tab.ui;
        let input = ui.address_input.read(cx);
        let typed = input.value().to_string();
        match &ui.address_suggestion {
            Some(rest) if input.cursor() == typed.len() => {
                let text = format!("{typed}{rest}");
                self.replace_address_text(text, window, cx);
            }
            _ => cx.propagate(),
        }
    }

    fn replace_address_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let tab_id = tab.model.id;
        let input = tab.ui.address_input.clone();
        input.update(cx, |s, cx| s.set_value(text, window, cx));
        scroll_to_path_end(input, window, cx);
        window.dispatch_action(Box::new(MoveToEnd), cx);
        // `set_value` emits no Change event, so refresh the suggestion here.
        self.refresh_address_suggestion(tab_id, cx);
    }

    fn on_address_typed(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            tab.ui.address_candidates.clear();
        }
        self.refresh_address_suggestion(tab_id, cx);
    }

    /// Suggests from the pane's visited folders (newest first), then favorites, then the disk.
    fn refresh_address_suggestion(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        let pinned: Vec<PathBuf> = self.settings.pinned_folders.clone();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        let recent: Vec<String> = tab
            .model
            .pane
            .history_back
            .iter()
            .rev()
            .filter_map(|loc| loc.as_local_path().map(Path::to_path_buf))
            .chain(pinned)
            .map(|path| path.display().to_string())
            .collect();
        let ui = &mut tab.ui;
        let typed = ui.address_input.read(cx).value().to_string();
        ui.address_suggestion =
            file_manager_core::suggest_path(&typed, &recent, dirs::home_dir().as_deref());
        cx.notify();
    }

    fn update_pane_filter(&mut self, tab_id: Uuid, query: String, cx: &mut Context<Self>) {
        let grid_cols = self.grid_view_columns();
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            let pane = &mut tab.model.pane;
            if pane.quick_filter != query {
                pane.quick_filter = query;
                pane.rebuild_filter();
                tab.reveal_cursor(grid_cols);
                cx.notify();
            }
        }
    }

    pub fn clear_pane_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let grid_cols = self.grid_view_columns();
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        tab.model.pane.quick_filter.clear();
        tab.model.pane.rebuild_filter();
        tab.reveal_cursor(grid_cols);
        let ui = &mut tab.ui;
        ui.filter_open = false;
        ui.filter_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    /// Enter in the filter: select the first match and move focus to the list, keeping the
    /// filter, so arrows walk the matches and Enter opens (or, in the picker, returns) one.
    fn focus_first_filter_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let grid_cols = self.grid_view_columns();
        if let Some(tab) = self.active_tab_mut()
            && !tab.model.pane.filtered_indices.is_empty()
        {
            tab.model.pane.selection.select_only(0);
            tab.model.pane.recompute_selection_bytes();
            tab.scroll_selection_to_item(0, grid_cols, ScrollStrategy::Top);
        }
        self.focus_handle.focus(window, cx);
        self.sync_preview_for_selection(cx);
        cx.notify();
    }

    fn close_pane_filter(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            tab.ui.filter_open = false;
            cx.notify();
        }
    }

    pub fn set_pane_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        let grid_cols = self.grid_view_columns();
        if let Some(tab) = self.active_tab_mut() {
            let pane = &mut tab.model.pane;
            pane.view_mode = mode;
            // Columns shows no groups, the other views do.
            pane.rebuild_filter();
            pane.select_first_column_entry();
            tab.reveal_cursor(grid_cols);
            self.save_session(None, cx);
            cx.notify();
        }
    }

    pub fn toggle_hidden_for_pane(&mut self, cx: &mut Context<Self>) {
        let grid_cols = self.grid_view_columns();
        if let Some(tab) = self.active_tab_mut() {
            let pane = &mut tab.model.pane;
            pane.show_hidden = !pane.show_hidden;
            pane.rebuild_filter();
            tab.reveal_cursor(grid_cols);
            self.save_session(None, cx);
            cx.notify();
        }
    }

    pub fn toggle_sort_column(&mut self, column: SortColumn, cx: &mut Context<Self>) {
        let grid_cols = self.grid_view_columns();
        if let Some(tab) = self.active_tab_mut() {
            let pane = &mut tab.model.pane;
            pane.sort.toggle_column(column);
            pane.resort();
            tab.reveal_cursor(grid_cols);
            self.save_session(None, cx);
            cx.notify();
        }
    }

    /// What the file picker does with an opened file: a file picker returns the selection, a
    /// save picker takes its name, a folder picker ignores it. `false`: no picker, or a save
    /// picker without a name field, so the file opens as usual.
    fn picker_takes_file(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(ref picker) = self.file_picker else {
            return false;
        };
        if !picker.options.directory && !picker.options.save {
            // Confirms the whole selection, so multi-select pickers return every file.
            self.confirm_file_picker(cx);
            return true;
        }
        if picker.options.save
            && let Some(ref input) = picker.save_input
            && let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned())
        {
            input.update(cx, |s, cx| s.set_value(name, window, cx));
            cx.notify();
            return true;
        }
        // A folder picker returns folders: a file does nothing, and is never launched from
        // inside the dialog.
        picker.options.directory
    }

    /// Opening a file inside an archive previews it; an encrypted archive asks for its password.
    fn open_archive_entry(
        &mut self,
        archive_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub fn open_location_or_file(
        &mut self,
        location: Location,
        is_dir: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_dir {
            self.navigate_pane(location, window, cx);
        } else if let Some(path) = location.as_local_path() {
            if self.picker_takes_file(path, window, cx) {
                return;
            }
            if is_supported_archive(path) {
                self.navigate_pane(Location::archive(path, ""), window, cx);
            } else {
                self.open_item_local(path.to_path_buf());
            }
        } else if let Location::Archive { archive_path, .. } = location {
            self.open_archive_entry(archive_path, window, cx);
        }
    }

    pub fn set_pane_group_by(&mut self, group_by: GroupBy, cx: &mut Context<Self>) {
        let grid_cols = self.grid_view_columns();
        if let Some(tab) = self.active_tab_mut() {
            tab.model.pane.set_group_by(group_by);
            tab.reveal_cursor(grid_cols);
            cx.notify();
        }
    }

    pub fn cycle_pane_group_by(&mut self, cx: &mut Context<Self>) {
        let next = self
            .active_tab()
            .map(|t| match t.model.pane.group_by {
                GroupBy::None => GroupBy::Type,
                GroupBy::Type => GroupBy::DateModified,
                GroupBy::DateModified => GroupBy::None,
            })
            .unwrap_or(GroupBy::None);
        self.set_pane_group_by(next, cx);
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

/// The folder containing `path`, with `path`'s name to preselect.
pub(super) fn parent_selecting(path: &Path) -> (Location, Option<String>) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let parent = path
        .parent()
        .map(Location::local)
        .unwrap_or_else(Location::home);
    (parent, name)
}

/// Folder and preselected entry for a navigation intent; `None` for the default start location
/// and for the file picker.
pub(super) fn launch_target(intent: &LaunchIntent) -> Option<(Location, Option<String>)> {
    match intent {
        LaunchIntent::OpenLocation(path)
        | LaunchIntent::OpenNewWindow {
            location: Some(path),
            ..
        } => Some((Location::local(path), None)),
        LaunchIntent::SelectFile(path)
        | LaunchIntent::OpenNewWindow {
            select_file: Some(path),
            ..
        } => Some(parent_selecting(path)),
        LaunchIntent::OpenDefault
        | LaunchIntent::OpenNewWindow { .. }
        | LaunchIntent::FilePicker(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_target_opens_folders_and_preselects_files() {
        let file = PathBuf::from("/data/docs/report.pdf");
        let folder = PathBuf::from("/data/docs");
        let in_parent = Some((Location::local(&folder), Some("report.pdf".to_string())));

        assert_eq!(
            launch_target(&LaunchIntent::OpenLocation(folder.clone())),
            Some((Location::local(&folder), None))
        );
        assert_eq!(
            launch_target(&LaunchIntent::SelectFile(file.clone())),
            in_parent
        );
        assert_eq!(
            launch_target(&LaunchIntent::OpenNewWindow {
                location: None,
                select_file: Some(file),
            }),
            in_parent
        );
        assert_eq!(launch_target(&LaunchIntent::OpenDefault), None);
        assert_eq!(
            launch_target(&LaunchIntent::FilePicker(Default::default())),
            None
        );
    }
}

/// Active tab index after closing tab `closed`, with `remaining` tabs left (at least one).
/// The active tab stays active; closing the active tab activates the one that took its slot,
/// or the new last tab.
fn active_index_after_close(active: usize, closed: usize, remaining: usize) -> usize {
    if closed < active {
        active - 1
    } else {
        active.min(remaining - 1)
    }
}

#[cfg(test)]
mod close_tab_tests {
    use super::active_index_after_close;

    #[test]
    fn closing_a_tab_keeps_the_same_tab_active() {
        // [A, B*, C] close A -> [B*, C]
        assert_eq!(active_index_after_close(1, 0, 2), 0);
        // [A, B*, C] close C -> [A, B*]
        assert_eq!(active_index_after_close(1, 2, 2), 1);
    }

    #[test]
    fn closing_the_active_tab_activates_its_neighbour() {
        // [A, B*, C] close B -> [A, C*]
        assert_eq!(active_index_after_close(1, 1, 2), 1);
        // [A, B, C*] close C -> [A, B*]
        assert_eq!(active_index_after_close(2, 2, 2), 1);
    }
}
