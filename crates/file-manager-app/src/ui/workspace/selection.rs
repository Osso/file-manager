//! Entry selection, marquee dragging, and column resizing.

use super::*;

#[cfg(test)]
mod tests;

impl Workspace {
    /// An internal or external drag has started; preserve the multi-selection instead of
    /// collapsing to the clicked row on mouse-up. The move also keeps the drag badge's
    /// Move/Copy word in step with Ctrl.
    pub(super) fn handle_entries_drag_move(
        &mut self,
        ev: &DragMoveEvent<DraggedEntries>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_collapse_selection = None;
        if self.drag_copy_held != ev.event.modifiers.control {
            self.drag_copy_held = ev.event.modifiers.control;
            cx.notify();
        }
    }

    /// Ctrl pressed or released mid-drag: repaint so the badge flips between Move and Copy
    /// (and the drop highlight follows the new kind) even while the pointer stands still.
    pub(super) fn handle_modifiers_changed(
        &mut self,
        ev: &ModifiersChangedEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag_copy_held != ev.modifiers.control {
            self.drag_copy_held = ev.modifiers.control;
            cx.notify();
        }
    }

    pub fn handle_entry_left_click(
        &mut self,
        vis_idx: usize,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.entry_claimed_mouse_down = true;
        self.marquee = None;
        self.context_menu = None;
        let open_target = self.double_clicked_entry(vis_idx, ev);
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let pane = &mut tab.model.pane;
        let defer = if open_target.is_some() {
            pane.selection.select_only(vis_idx);
            false
        } else {
            apply_entry_left_mouse_down_selection(
                &mut pane.selection,
                vis_idx,
                ev.modifiers.shift,
                ev.modifiers.control,
            )
        };
        pane.recompute_selection_bytes();
        self.pending_collapse_selection = pane
            .visible_entry(vis_idx)
            .filter(|_| defer)
            .map(|entry| (tab.model.id, entry.location.clone()));

        self.focus_handle.focus(window, cx);
        if let Some((loc, is_dir)) = open_target {
            self.open_location_or_file(loc, is_dir, window, cx);
        } else {
            self.sync_preview_for_selection(cx);
            cx.notify();
        }
    }

    /// The item at `vis_idx` (location, is a folder) when this click completes a double-click
    /// on it; counts the click either way.
    fn double_clicked_entry(
        &mut self,
        vis_idx: usize,
        ev: &MouseDownEvent,
    ) -> Option<(Location, bool)> {
        let has_selection_modifiers = ev.modifiers.shift || ev.modifiers.control;
        let clicked_entry = self
            .active_tab()
            .and_then(|tab| tab.model.pane.visible_entry(vis_idx))
            .map(|e| (e.location.clone(), e.is_dir()));
        let Some((location, is_dir)) = clicked_entry else {
            self.entry_double_click.reset();
            return None;
        };
        self.entry_double_click
            .register_click(location.clone(), ev.click_count, has_selection_modifiers)
            .then_some((location, is_dir))
    }

    /// A double click on a divider: the default Details column widths.
    fn reset_column_widths(&mut self, cx: &mut Context<Self>) {
        self.column_resize = None;
        let defaults = AppSettings::default();
        self.settings.details_col_name = defaults.details_col_name;
        self.settings.details_col_modified = defaults.details_col_modified;
        self.settings.details_col_type = defaults.details_col_type;
        self.settings.details_col_size = defaults.details_col_size;
        self.save_settings(cx);
        cx.notify();
    }

    /// Starts drag-resizing a Details view column divider (double-click resets all widths).
    pub fn begin_column_resize(
        &mut self,
        divider: ColumnDivider,
        ev: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        if ev.click_count >= 2 {
            return self.reset_column_widths(cx);
        }
        let (pref_name, pref_mod, pref_type, pref_size) = self.details_column_widths();
        let pane_w = self.measured_pane_width();
        let layout =
            compute_details_column_layout(pane_w, pref_name, pref_mod, pref_type, pref_size);
        let pane_avail_cols = (layout.avail_w - layout.min_gutter_w).max(DETAILS_DRAG_MIN_NAME_PX);
        self.column_resize = Some(ColumnResizeState {
            divider,
            start_x: ev.position.x.into(),
            pane_avail_cols,
            start_name: layout.name_w,
            start_modified: layout.mod_w,
            start_type: layout.type_w,
            start_size: layout.size_w,
            pref_modified: pref_mod,
            pref_type,
            pref_size,
            show_modified: layout.show_modified,
            show_type: layout.show_type,
            show_size: layout.show_size,
            moved: false,
        });
        cx.notify();
    }

    /// Routes pointer motion to the active drag: video volume or scrub, Details column resize,
    /// or rubber-band selection.
    pub(super) fn handle_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.track_video_drag(ev, cx) {
            return;
        }
        if self.column_resize.is_some() {
            self.track_column_resize(ev, cx);
            return;
        }
        if self.marquee.is_some() {
            self.track_marquee(ev, cx);
        }
    }

    /// Updates a video volume or scrub drag; returns `false` when neither is in progress.
    fn track_video_drag(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        if self
            .video_playback
            .as_ref()
            .is_some_and(|v| v.dragging_volume)
        {
            if !ev.dragging() {
                if let Some(video) = self.video_playback.as_mut() {
                    video.dragging_volume = false;
                }
                self.save_settings(cx);
                cx.notify();
                return true;
            }
            self.video_set_volume_from_position(ev.position.x, false, cx);
            return true;
        }

        if self.video_playback.as_ref().is_some_and(|v| v.scrubbing) {
            if !ev.dragging() {
                if let Some(video) = self.video_playback.as_mut() {
                    video.scrubbing = false;
                }
                cx.notify();
                return true;
            }
            self.video_seek_to_position(ev.position.x, false, cx);
            return true;
        }
        false
    }

    /// Applies a Details column divider drag, finishing it when the button is released.
    fn track_column_resize(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(resize) = self.column_resize.clone() else {
            return;
        };
        if !ev.dragging() {
            self.finish_column_resize(cx);
            return;
        }
        let curr_x: f32 = ev.position.x.into();
        let dx = curr_x - resize.start_x;
        if !resize.moved && dx.abs() < 1.0 {
            return;
        }
        if let Some(state) = self.column_resize.as_mut() {
            state.moved = true;
        }
        let (next_name, next_mod, next_type, next_size) = compute_column_resize_drag(&resize, dx);
        self.settings.details_col_name = next_name;
        self.settings.details_col_modified = next_mod;
        self.settings.details_col_type = next_type;
        self.settings.details_col_size = next_size;
        cx.notify();
    }

    fn finish_entry_click(&mut self, cx: &mut Context<Self>) {
        self.entry_claimed_mouse_down = false;
        let Some((tab_id, pressed)) = self.pending_collapse_selection.take() else {
            return;
        };
        let Some(tab) = self.active_tab_mut().filter(|tab| tab.model.id == tab_id) else {
            return;
        };
        if !cx.has_active_drag() && collapse_to_pressed_item(&mut tab.model.pane, &pressed) {
            self.sync_preview_for_selection(cx);
            cx.notify();
        }
    }

    pub(in crate::ui) fn handle_mouse_up(
        &mut self,
        _ev: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_entry_click(cx);
        let mut save_video_prefs = false;
        if let Some(video) = self.video_playback.as_mut() {
            if video.scrubbing {
                video.scrubbing = false;
                cx.notify();
            }
            if video.dragging_volume {
                video.dragging_volume = false;
                save_video_prefs = true;
                cx.notify();
            }
        }
        if save_video_prefs {
            self.save_settings(cx);
        }
        self.finish_column_resize(cx);
        self.finish_marquee_selection(cx);
    }

    fn finish_column_resize(&mut self, cx: &mut Context<Self>) {
        if let Some(resize) = self.column_resize.take() {
            if resize.moved {
                self.save_settings(cx);
            }
            cx.notify();
        }
    }

    pub(super) fn iter_selected_entries(&self) -> impl Iterator<Item = &FileEntry> {
        self.active_tab()
            .into_iter()
            .flat_map(|tab| tab.model.pane.iter_selected_entries())
    }

    pub fn selected_local_paths(&self) -> Vec<PathBuf> {
        self.iter_selected_entries()
            .filter_map(|entry| entry.location.as_local_path())
            .map(Path::to_owned)
            .collect()
    }

    /// The selected files on disk, for `action`. Items inside an archive have no path on disk;
    /// a selection of only those gets a toast saying `action` cannot use them.
    pub fn selected_local_paths_for(
        &mut self,
        action: &str,
        cx: &mut Context<Self>,
    ) -> Vec<PathBuf> {
        let paths = self.selected_local_paths();
        if paths.is_empty()
            && self
                .active_tab()
                .is_some_and(|tab| !tab.model.pane.selection.is_empty())
        {
            let msg =
                format!("{action} works only on files on disk, not on items inside an archive.");
            self.show_toast(msg, ToastKind::Info, cx);
        }
        paths
    }
}

/// Computes updated `(name, modified, type, size)` Details column widths during a right-edge
/// divider drag.
///
/// Shrinking any column narrows only that column (shifting trailing columns leftward and opening
/// more empty space on the right). Widening a column consumes available extra right-side space
/// first up to `resize.pane_avail_cols` (preserving the minimum right gutter), and when widening a
/// secondary column while already flush with the minimum right gutter, yields width from `Name`
/// down to `DETAILS_DRAG_MIN_NAME_PX`.
pub(super) fn compute_column_resize_drag(
    resize: &ColumnResizeState,
    dx: f32,
) -> (u16, u16, u16, u16) {
    let vis_mod = if resize.show_modified {
        resize.start_modified
    } else {
        0.0
    };
    let vis_type = if resize.show_type {
        resize.start_type
    } else {
        0.0
    };
    let vis_size = if resize.show_size {
        resize.start_size
    } else {
        0.0
    };

    let (next_name, next_mod, next_type, next_size) = match resize.divider {
        ColumnDivider::Name => {
            let max_name = (resize.pane_avail_cols - vis_mod - vis_type - vis_size)
                .clamp(DETAILS_DRAG_MIN_NAME_PX, 2000.0);
            let next_name = (resize.start_name + dx).clamp(DETAILS_DRAG_MIN_NAME_PX, max_name);
            (
                next_name,
                resize.pref_modified,
                resize.pref_type,
                resize.pref_size,
            )
        }
        ColumnDivider::Modified => {
            let other_sec = vis_type + vis_size;
            let max_mod =
                (resize.pane_avail_cols - DETAILS_DRAG_MIN_NAME_PX - other_sec).clamp(96.0, 420.0);
            let next_mod = (resize.start_modified + dx).clamp(96.0, max_mod);
            let overflow =
                (resize.start_name + next_mod + other_sec - resize.pane_avail_cols).max(0.0);
            let next_name = (resize.start_name - overflow).max(DETAILS_DRAG_MIN_NAME_PX);
            (next_name, next_mod, resize.pref_type, resize.pref_size)
        }
        ColumnDivider::Type => {
            let other_sec = vis_mod + vis_size;
            let max_type =
                (resize.pane_avail_cols - DETAILS_DRAG_MIN_NAME_PX - other_sec).clamp(76.0, 420.0);
            let next_type = (resize.start_type + dx).clamp(76.0, max_type);
            let overflow =
                (resize.start_name + next_type + other_sec - resize.pane_avail_cols).max(0.0);
            let next_name = (resize.start_name - overflow).max(DETAILS_DRAG_MIN_NAME_PX);
            (next_name, resize.pref_modified, next_type, resize.pref_size)
        }
        ColumnDivider::Size => {
            let other_sec = vis_mod + vis_type;
            let max_size =
                (resize.pane_avail_cols - DETAILS_DRAG_MIN_NAME_PX - other_sec).clamp(68.0, 300.0);
            let next_size = (resize.start_size + dx).clamp(68.0, max_size);
            let overflow =
                (resize.start_name + next_size + other_sec - resize.pane_avail_cols).max(0.0);
            let next_name = (resize.start_name - overflow).max(DETAILS_DRAG_MIN_NAME_PX);
            (next_name, resize.pref_modified, resize.pref_type, next_size)
        }
    };

    (
        next_name.round() as u16,
        next_mod.round() as u16,
        next_type.round() as u16,
        next_size.round() as u16,
    )
}

/// Ctrl+arrows move the cursor and Shift anchor without changing the selected files.
pub(super) fn move_pane_focus(pane: &mut PaneModel, key: &str, cols: usize) -> bool {
    let grid = pane.view_mode.for_location(&pane.location) == ViewMode::Grid;
    let step = if matches!(key, "up" | "left") { -1 } else { 1 };
    match key {
        "up" | "down" if grid => {
            let Some(target) = pane.grid_rows_from_cursor(step, cols) else {
                return false;
            };
            pane.selection.focus(target);
            true
        }
        "left" | "right" if !grid => false,
        "up" | "down" | "left" | "right" => pane
            .selection
            .move_focus(step, pane.filtered_indices.len())
            .is_some(),
        _ => false,
    }
}

/// A reload or size sort can move the pressed item before the button is released.
fn collapse_to_pressed_item(pane: &mut PaneModel, pressed: &Location) -> bool {
    let row = pane.selection.selected.iter().copied().find(|&index| {
        pane.visible_entry(index)
            .is_some_and(|entry| &entry.location == pressed)
    });
    let Some(row) = row else { return false };
    pane.selection.select_only(row);
    pane.recompute_selection_bytes();
    true
}

/// Updates a pane's `SelectionSet` on primary mouse-down over `vis_idx`.
///
/// Returns `true` when `vis_idx` was already part of a multi-selection (`len() > 1`) with no
/// modifier keys held, meaning the collapse to the pressed item must be deferred until
/// mouse-up so dragging any selected item carries the entire selection instead of collapsing it.
pub(super) fn apply_entry_left_mouse_down_selection(
    selection: &mut file_manager_core::SelectionSet,
    vis_idx: usize,
    shift: bool,
    control: bool,
) -> bool {
    if shift {
        selection.select_range(vis_idx, control);
        false
    } else if control {
        selection.toggle(vis_idx);
        false
    } else if selection.contains(vis_idx) && selection.len() > 1 {
        true
    } else {
        selection.select_only(vis_idx);
        false
    }
}
