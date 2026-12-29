//! Tabs: opening, restoring, selecting and closing them.

use super::directory::leave_missing_folder;
use super::navigation::subscribe_filter_input;
use super::*;
use file_manager_core::stand_in_for_missing;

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
            grid: layout::GridLayout::new(),
            columns: columns::ColumnsState::default(),
            crumb_scroll: ScrollHandle::new(),
            crumb_pin_end: Cell::new(true),
            crumb_last_path: RefCell::new(String::new()),
            address_input,
            filter_input,
            filter_open: false,
            initial_address: None,
            address_candidates: Vec::new(),
            address_suggestion: None,
            watcher: None,
            watch_ticket: 0,
            missing_saved_location: None,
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

    /// Opens `location` in a new tab, with `select` preselected once it is listed.
    pub fn open_tab_with_selection(
        &mut self,
        location: Location,
        pending_select: Option<Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut model = TabModel::new(
            location,
            self.settings.default_view_mode,
            self.settings.show_hidden_files,
        );
        model.pane.group_by = self.settings.default_group_by;
        model.pane.pending_selection = pending_select.into_iter().collect();
        model.pane.entry_filter = self.active_filter_matcher();
        model.pane.preselects = !self
            .file_picker
            .as_ref()
            .is_some_and(|picker| picker.options.directory);
        let tab_id = model.id;
        let ui = self.create_pane_ui(tab_id, &model.pane.location, window, cx);
        self.tabs.push(TabUiState { model, ui });
        self.activate_tab(self.tabs.len() - 1);
        self.focus_after_tab_change(window, cx);
        self.reload_pane_by_id(tab_id, cx);
        self.rebind_watcher(tab_id);
        self.save_session(Some(window), cx);
        cx.notify();
    }

    pub(crate) fn restore_tabs_from_session(
        &mut self,
        session: SavedWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for saved in session.tabs {
            let stand_in = stand_in_for_missing(&saved.location);
            let missing = stand_in.is_some().then(|| saved.location.clone());
            let shown = stand_in.unwrap_or(saved.location);
            let mut model = TabModel::new(shown, saved.view_mode, saved.show_hidden);
            model.pane.sort = saved.sort;
            model.pane.group_by = saved.group_by;
            let mut ui = self.create_pane_ui(model.id, &model.pane.location, window, cx);
            ui.missing_saved_location = missing;
            self.tabs.push(TabUiState { model, ui });
        }

        if !self.tabs.is_empty() {
            self.activate_tab(session.active_tab_index.min(self.tabs.len() - 1));
            // Load ONLY the active tab immediately; defer inactive restored tabs until clicked
            // so restoring 10 tabs is just as fast as opening 1.
            for (idx, tab) in self.tabs.iter().enumerate() {
                if idx != self.active_tab_index {
                    self.deferred_panes.insert(tab.model.id);
                }
            }
            let active_tab_id = self.tabs[self.active_tab_index].model.id;
            self.reload_pane_by_id(active_tab_id, cx);
            self.rebind_watcher(active_tab_id);
        }
    }

    fn ensure_active_tab_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab_id) = self.active_tab().map(|t| t.model.id) else {
            return;
        };
        if !self.deferred_panes.remove(&tab_id) {
            return;
        }
        // Restored tabs have no watcher before their first activation.
        if !self.step_pane(tab_id, leave_missing_folder, window, cx) {
            self.reload_pane_by_id(tab_id, cx);
            self.rebind_watcher(tab_id);
        }
    }

    /// Reveal the tab once, not on every render: the user can still scroll away from it.
    fn activate_tab(&mut self, index: usize) {
        self.active_tab_index = index;
        self.tab_scroll.scroll_to_item(index);
    }

    pub fn select_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.tabs.len() {
            self.activate_tab(index);
            self.context_menu = None;
            self.focus_after_tab_change(window, cx);
            self.ensure_active_tab_loaded(window, cx);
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
            self.cleanup_disk_analyzer_without_tab(cx);
            let active = active_index_after_close(self.active_tab_index, index, self.tabs.len());
            self.activate_tab(active);
            self.context_menu = None;
            self.focus_after_tab_change(window, cx);
            self.ensure_active_tab_loaded(window, cx);
            self.sync_preview_for_selection(cx);
            self.save_session(Some(window), cx);
            cx.notify();
        }
    }

    /// A scan whose last analyzer tab was closed stops: nothing shows it any more (user
    /// decision 2026-12-11). A pending trash/delete prompt is dismissed too, so Enter after
    /// reopening cannot reuse a prompt the user no longer sees; `dismiss_trash_prompt`
    /// keeps a prompt whose delete is already running.
    fn cleanup_disk_analyzer_without_tab(&mut self, cx: &mut Context<Self>) {
        let shown = self
            .tabs
            .iter()
            .any(|tab| tab.model.pane.location == Location::DiskAnalyzer);
        if !shown {
            if self.disk_analyzer.scanning {
                self.cancel_disk_scan(cx);
            }
            self.disk_analyzer.dismiss_trash_prompt();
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
/// edit unless a transfer prompt took focus. Typing updates the suggestion.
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
                let raw = state.read(cx).value();
                this.commit_address_input(tab_id, &raw, window, cx);
            }
            InputEvent::Blur
                if this.conflict_queue.is_empty() && !this.shows_quit_transfers_prompt() =>
            {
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
