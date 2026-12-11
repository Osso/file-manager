//! Tabs: opening, restoring, selecting and closing them.

use super::navigation::subscribe_filter_input;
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

        let sub_addr = subscribe_address_input(&address_input, tab_id, window, cx);
        let sub_filter = subscribe_filter_input(&filter_input, tab_id, window, cx);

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
        self.open_visible_tab(location, None, window, cx);
    }

    /// Opens `location` in a new tab with `select` preselected, showing the tab bar first.
    pub(super) fn open_visible_tab(
        &mut self,
        location: Location,
        select: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.show_tabs {
            self.settings.show_tabs = true;
            self.save_settings(cx);
        }
        self.open_tab_with_selection(location, select, window, cx);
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
        model.pane.pending_select_names = pending_select.into_iter().collect();
        model.pane.entry_filter = self.active_filter_matcher();
        model.pane.preselects = !self
            .file_picker
            .as_ref()
            .is_some_and(|picker| picker.options.directory);
        let tab_id = model.id;
        let ui = self.create_pane_ui(tab_id, &location, window, cx);
        self.tabs.push(TabUiState { model, ui });
        self.active_tab_index = self.tabs.len() - 1;
        self.focus_after_tab_change(window, cx);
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
            model.pane.group_by = saved.group_by;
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
            self.focus_after_tab_change(window, cx);
            self.ensure_active_tab_loaded(cx);
            self.sync_preview_for_selection(cx);
            self.save_session(Some(window), cx);
            cx.notify();
        }
    }

    pub fn close_tab_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        // Closing the last tab closes the window (user decision 2026-12-11).
        if self.tabs.len() <= 1 {
            self.close_window(window, cx);
            return;
        }
        if index < self.tabs.len() {
            let removed_id = self.tabs.remove(index).model.id;
            self.deferred_panes.remove(&removed_id);
            self.cancel_pane_jobs(removed_id);
            self.stop_disk_scan_without_analyzer_tab(cx);
            self.active_tab_index =
                active_index_after_close(self.active_tab_index, index, self.tabs.len());
            self.context_menu = None;
            self.focus_after_tab_change(window, cx);
            self.ensure_active_tab_loaded(cx);
            self.sync_preview_for_selection(cx);
            self.save_session(Some(window), cx);
            cx.notify();
        }
    }

    /// A scan whose last analyzer tab was closed stops: nothing shows it any more (user
    /// decision 2026-12-11).
    fn stop_disk_scan_without_analyzer_tab(&mut self, cx: &mut Context<Self>) {
        let shown = self
            .tabs
            .iter()
            .any(|tab| tab.model.pane.location == Location::DiskAnalyzer);
        if self.disk_analyzer.scanning && !shown {
            self.cancel_disk_scan(cx);
        }
    }

    /// Gives keys back to the workspace when another tab becomes active: the address or filter
    /// field of the tab left behind is no longer drawn, so keys left on it would reach no
    /// binding. An open overlay (dialog, palette, prompt) keeps its focus.
    fn focus_after_tab_change(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.overlay_open() {
            self.focus_handle.focus(window, cx);
        }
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

/// Address bar of tab `tab_id`: Enter goes to the typed path, leaving the field cancels the
/// edit (not when a transfer conflict prompt took the focus: the field gets it back, as
/// typed, when the prompt is answered), typing updates the suggestion.
fn subscribe_address_input(
    input: &Entity<InputState>,
    tab_id: Uuid,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Subscription {
    cx.subscribe_in(
        input,
        window,
        move |this, state, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let raw = state.read(cx).value().to_string();
                this.commit_address_input(tab_id, &raw, window, cx);
            }
            InputEvent::Blur if this.conflict_queue.is_empty() => {
                this.cancel_address_edit(tab_id, window, cx);
            }
            InputEvent::Change => this.on_address_typed(tab_id, cx),
            _ => {}
        },
    )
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
