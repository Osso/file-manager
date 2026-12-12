//! Pane navigation and pane controls.

use super::*;

impl Workspace {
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
        // The analyzer is a tab of its own: a place opened from it opens in another tab (user
        // decision 2026-12-11).
        let from_analyzer = self
            .active_tab()
            .is_some_and(|tab| tab.model.pane.location == Location::DiskAnalyzer);
        if from_analyzer && target != Location::DiskAnalyzer {
            self.open_tab_with_selection(target, select, window, cx);
        } else {
            self.move_active_pane(target, select, window, cx);
        }
    }

    /// Shows `target` in the active pane; see `navigate_pane_selecting`.
    fn move_active_pane(
        &mut self,
        target: Location,
        select: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_collapse_selection = None;
        let grid_cols = self.grid_view_columns();
        let listing_on_its_way = self
            .active_tab()
            .is_some_and(|tab| self.listings_in_flight.contains_key(&tab.model.id));
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let tab_id = tab.model.id;
        let changed = tab.model.pane.navigate_to(target.clone());
        if changed {
            tab.model.pane.pending_select_names = select.into_iter().collect();
        } else if let Some(name) = select {
            match tab.model.pane.select_names(std::slice::from_ref(&name)) {
                Some(idx) => tab.scroll_selection_to_item(idx, grid_cols, ScrollStrategy::Center),
                // Not listed yet: the listing on its way selects it. With none on its way the
                // name is not here (hidden, filtered out), and a later refresh must not clear
                // the selection looking for it.
                None if listing_on_its_way => tab.model.pane.pending_select_names = vec![name],
                None => {}
            }
        }
        // The filter is cleared and closed with the folder; the same folder keeps it (and its box).
        show_pane_location(&mut tab.ui, target.display_path(), changed, window, cx);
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
        let Some(tab_id) = self.active_tab().map(|t| t.model.id) else {
            return;
        };
        if self.step_pane(tab_id, step, window, cx) {
            self.save_session(Some(window), cx);
            cx.notify();
        }
    }

    /// Moves pane `tab_id` with `step`. When it moved, shows the new path in the address bar,
    /// clears the filter, and reloads and watches the new folder; a restored tab not yet opened
    /// loads when it is. Whether the pane moved.
    pub(super) fn step_pane(
        &mut self,
        tab_id: Uuid,
        step: impl FnOnce(&mut PaneModel) -> Option<Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return false;
        };
        let Some(loc) = step(&mut tab.model.pane) else {
            return false;
        };
        // The address field is no longer drawn: keys left on it would reach no binding.
        let editing_here = tab.ui.address_input.focus_handle(cx).is_focused(window);
        show_pane_location(&mut tab.ui, loc.display_path(), true, window, cx);
        if editing_here {
            self.focus_handle.focus(window, cx);
        }
        if !self.deferred_panes.contains(&tab_id) {
            self.reload_pane_by_id(tab_id, cx);
            self.rebind_watcher(tab_id, cx);
        }
        true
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

    fn update_pane_filter(&mut self, tab_id: Uuid, query: String, cx: &mut Context<Self>) {
        let grid_cols = self.grid_view_columns();
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            let pane = &mut tab.model.pane;
            if pane.quick_filter != query {
                pane.set_quick_filter(query);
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
    /// An empty filter only closes, leaving the selection alone.
    fn focus_first_filter_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let grid_cols = self.grid_view_columns();
        if let Some(tab) = self.active_tab_mut()
            && tab.model.pane.quick_filter.trim().is_empty()
        {
            tab.ui.filter_open = false;
        } else if let Some(tab) = self.active_tab_mut()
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

    /// What the file picker does with an opened file: a file picker returns the selection (or
    /// the file alone when it is not selected, as a search hit), a save picker goes to its
    /// folder and takes its name, a folder picker ignores it. `false`: no picker, or a save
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
            if self.selected_local_paths().iter().any(|p| p == path) {
                // Confirms the whole selection, so multi-select pickers return every file.
                self.confirm_file_picker(cx);
            } else if let Some(refusal) = self.picker_filter_refusal(path) {
                self.show_toast(refusal, ToastKind::Error, cx);
            } else {
                self.emit_file_picker_result(vec![path.to_path_buf()], cx);
            }
            return true;
        }
        if picker.options.save
            && let Some(input) = picker.save_input.clone()
            && let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned())
        {
            let shown = self
                .active_tab()
                .and_then(|t| t.model.pane.location.as_local_path());
            if let Some(parent) = path.parent()
                && shown != Some(parent)
            {
                self.navigate_pane(Location::local(parent), window, cx);
            }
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

/// Shows `display` in the pane's address bar, ending an address edit (its completions and
/// suggestion go with it); with `new_folder` the filter is emptied and closed too.
fn show_pane_location(
    ui: &mut PaneUiState,
    display: String,
    new_folder: bool,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    ui.editing_address = false;
    ui.address_candidates.clear();
    ui.address_suggestion = None;
    ui.address_input
        .update(cx, |s, cx| s.set_value(display, window, cx));
    if new_folder {
        ui.filter_open = false;
        ui.filter_input
            .update(cx, |s, cx| s.set_value("", window, cx));
    }
}

/// Quick filter of tab `tab_id`: typing filters, Enter moves to the first match (Ctrl+Enter in
/// the picker confirms), leaving it empty closes it.
pub(super) fn subscribe_filter_input(
    input: &Entity<InputState>,
    tab_id: Uuid,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Subscription {
    cx.subscribe_in(
        input,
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
    )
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
