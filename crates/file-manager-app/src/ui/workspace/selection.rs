//! Entry selection, marquee dragging, and column resizing.

use super::*;

impl Workspace {
    /// An internal or external drag has started; preserve the multi-selection instead of
    /// collapsing to the clicked row on mouse-up.
    pub(super) fn handle_entries_drag_move(
        &mut self,
        _ev: &DragMoveEvent<DraggedEntries>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.pending_collapse_selection = None;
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
        let has_selection_modifiers = ev.modifiers.shift || ev.modifiers.control;
        let clicked_entry = self
            .active_tab()
            .and_then(|tab| tab.model.pane.visible_entry(vis_idx))
            .map(|e| (e.location.clone(), e.is_dir()));
        let is_double_click = clicked_entry.as_ref().is_some_and(|(loc, _)| {
            self.entry_double_click.register_click(
                loc.clone(),
                ev.click_count,
                has_selection_modifiers,
            )
        });
        if clicked_entry.is_none() {
            self.entry_double_click.reset();
        }
        let (open_target, next_pending_collapse) = {
            let Some(tab) = self.active_tab_mut() else {
                return;
            };
            let tab_id = tab.model.id;
            let pane = &mut tab.model.pane;
            if is_double_click {
                pane.selection.select_only(vis_idx);
                pane.recompute_selection_bytes();
                (clicked_entry, None)
            } else {
                let defer_collapse = apply_entry_left_mouse_down_selection(
                    &mut pane.selection,
                    vis_idx,
                    ev.modifiers.shift,
                    ev.modifiers.control,
                );
                pane.recompute_selection_bytes();
                (None, defer_collapse.then_some((tab_id, vis_idx)))
            }
        };
        self.pending_collapse_selection = next_pending_collapse;

        self.focus_handle.focus(window, cx);
        if let Some((loc, is_dir)) = open_target {
            self.open_location_or_file(loc, is_dir, window, cx);
        } else {
            self.sync_preview_for_selection(cx);
            cx.notify();
        }
    }

    /// Starts rubber-band drag selection when left-clicking empty background inside a file list.
    pub fn begin_marquee_selection(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::take(&mut self.entry_claimed_mouse_down) {
            return;
        }
        self.pending_collapse_selection = None;
        self.entry_double_click.reset();
        self.context_menu = None;
        self.focus_handle.focus(window, cx);

        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let tab_id = tab.model.id;
        let additive = ev.modifiers.control;

        let (bounds_y, scroll_y) = {
            let state = tab.ui.scroll_handle.0.borrow();
            let by: f32 = state.base_handle.bounds().origin.y.into();
            let sy: f32 = state.base_handle.offset().y.into();
            (by, sy)
        };

        let pane = &mut tab.model.pane;
        let initial_selection: Vec<usize> = if additive {
            pane.selection.selected.iter().copied().collect()
        } else {
            pane.selection.clear();
            pane.recompute_selection_bytes();
            Vec::new()
        };

        let origin_x: f32 = ev.position.x.into();
        let origin_y: f32 = ev.position.y.into();

        self.marquee = Some(MarqueeSelection {
            tab_id,
            origin_x,
            origin_y,
            origin_content_y: origin_y - bounds_y - scroll_y,
            current_x: origin_x,
            current_y: origin_y,
            active: false,
            additive,
            initial_selection,
        });

        self.sync_preview_for_selection(cx);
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
            self.column_resize = None;
            self.settings.details_col_name = 0;
            self.settings.details_col_modified = 164;
            self.settings.details_col_type = 144;
            self.settings.details_col_size = 106;
            self.save_settings(cx);
            cx.notify();
            return;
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
            start_modified: if layout.show_modified {
                layout.mod_w
            } else {
                pref_mod
            },
            start_type: if layout.show_type {
                layout.type_w
            } else {
                pref_type
            },
            start_size: if layout.show_size {
                layout.size_w
            } else {
                pref_size
            },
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

    /// Extends the rubber-band selection to the pointer, auto-scrolling past the list edges.
    fn track_marquee(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !ev.dragging() {
            self.finish_marquee_selection(cx);
            return;
        }
        let curr_x: f32 = ev.position.x.into();
        let curr_y: f32 = ev.position.y.into();
        let Some(drag) = self.move_marquee_pointer(curr_x, curr_y) else {
            return;
        };
        let Some(tab) = self.active_tab().filter(|tab| tab.model.id == drag.tab_id) else {
            self.marquee = None;
            return;
        };

        let pane = &tab.model.pane;
        let view_mode = pane.view_mode.for_location(&pane.location);
        let grid_cols = self.grid_view_columns();
        // Grid numbers items; lists number display rows, group headers included.
        let (item_count, total_rows) = if view_mode == ViewMode::Grid {
            let total = pane.filtered_indices.len();
            (total, total.div_ceil(grid_cols.max(1)))
        } else {
            (pane.details_rows.len(), pane.details_rows.len())
        };
        // Note: `UniformListScrollState::last_item_size.item` is the viewport size, NOT a single
        // row's height. Use the exact fixed `px(...)` row heights rendered by `views.rs`.
        let row_h = match view_mode {
            ViewMode::Details => self.details_row_height(),
            ViewMode::Compact | ViewMode::Columns => self.compact_row_height(),
            ViewMode::Grid => self.grid_row_height(),
        };
        let handle = &tab.ui.scroll_handle;
        let viewport = handle.0.borrow().base_handle.bounds();
        let (bounds_x, bounds_y): (f32, f32) = (viewport.origin.x.into(), viewport.origin.y.into());
        let bounds_w: f32 = viewport.size.width.into();
        let scroll_y = auto_scroll_marquee(handle, curr_y, (total_rows as f32) * row_h);

        let start_local_x = drag.origin_x - bounds_x;
        let curr_local_x = curr_x - bounds_x;
        let curr_content_y = curr_y - bounds_y - scroll_y;
        let rect = MarqueeRect {
            left: start_local_x.min(curr_local_x),
            top: drag.origin_content_y.min(curr_content_y),
            right: start_local_x.max(curr_local_x),
            bottom: drag.origin_content_y.max(curr_content_y),
        };
        let row_x_bounds = self.marquee_row_x_bounds(view_mode, bounds_w);
        let raw_hits = compute_marquee_hits(
            view_mode,
            item_count,
            grid_cols,
            row_h,
            bounds_w,
            row_x_bounds,
            rect,
        );

        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        select_marquee_hits(&mut tab.model.pane, view_mode, raw_hits, drag);
        cx.notify();
    }

    /// Records the pointer on the marquee and returns the drag once it has moved past the
    /// 4 px threshold; `None` before that or with no marquee.
    fn move_marquee_pointer(&mut self, x: f32, y: f32) -> Option<MarqueeDrag> {
        let m = self.marquee.as_mut()?;
        m.current_x = x;
        m.current_y = y;
        if !m.active {
            if (x - m.origin_x).abs() < 4.0 && (y - m.origin_y).abs() < 4.0 {
                return None;
            }
            m.active = true;
        }
        Some(MarqueeDrag {
            tab_id: m.tab_id,
            origin_x: m.origin_x,
            origin_content_y: m.origin_content_y,
            additive: m.additive,
            initial_selection: m.initial_selection.clone(),
        })
    }

    /// The x range (list-local) a list row covers for the marquee; the whole width in Grid.
    fn marquee_row_x_bounds(&self, view_mode: ViewMode, bounds_w: f32) -> (f32, f32) {
        match view_mode {
            ViewMode::Details => {
                let pane_w = if bounds_w > 60.0 {
                    bounds_w
                } else {
                    self.measured_pane_width()
                };
                let (col_name_w, col_mod_w, col_type_w, col_size_w) = self.details_column_widths();
                let layout = compute_details_column_layout(
                    pane_w, col_name_w, col_mod_w, col_type_w, col_size_w,
                );
                (6.0, (6.0 + layout.total_cols_w + 20.0).min(bounds_w))
            }
            ViewMode::Compact => (6.0, (bounds_w - LIST_MARQUEE_GUTTER_PX).max(6.0)),
            ViewMode::Columns => (6.0, (bounds_w - 6.0).max(6.0)),
            ViewMode::Grid => (0.0, bounds_w),
        }
    }

    /// Selects only row `index` of the active tab when that is still tab `tab_id` and the row
    /// is still shown; `true` when it did.
    fn collapse_selection_to(&mut self, tab_id: Uuid, index: usize) -> bool {
        let Some(tab) = self.active_tab_mut() else {
            return false;
        };
        let pane = &mut tab.model.pane;
        if tab.model.id != tab_id || pane.visible_entry(index).is_none() {
            return false;
        }
        pane.selection.select_only(index);
        pane.recompute_selection_bytes();
        true
    }

    pub(super) fn handle_mouse_up(
        &mut self,
        _ev: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.entry_claimed_mouse_down = false;
        if let Some((col_tab_id, col_idx)) = self.pending_collapse_selection.take()
            && !cx.has_active_drag()
            && self.collapse_selection_to(col_tab_id, col_idx)
        {
            self.sync_preview_for_selection(cx);
            cx.notify();
        }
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

    fn finish_marquee_selection(&mut self, cx: &mut Context<Self>) {
        if self.marquee.take().is_some() {
            self.sync_preview_for_selection(cx);
            cx.notify();
        }
    }

    /// Returns `(left, top, width, height)` in viewport-local pixels when a rubber-band selection
    /// box is actively being dragged.
    pub fn active_marquee_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let m = self.marquee.as_ref()?;
        if !m.active {
            return None;
        }
        let tab = self.active_tab()?;
        if tab.model.id != m.tab_id {
            return None;
        }
        let state = tab.ui.scroll_handle.0.borrow();
        let b = state.base_handle.bounds();
        let bx: f32 = b.origin.x.into();
        let by: f32 = b.origin.y.into();
        let bw: f32 = b.size.width.into();
        let bh: f32 = b.size.height.into();
        if bw <= 0.0 || bh <= 0.0 {
            return None;
        }
        let scroll_y: f32 = state.base_handle.offset().y.into();

        let x1 = m.origin_x - bx;
        let x2 = m.current_x - bx;
        let y1 = m.origin_content_y + scroll_y;
        let y2 = m.current_y - by;

        let left = x1.min(x2).clamp(0.0, bw);
        let right = x1.max(x2).clamp(0.0, bw);
        let top = y1.min(y2).clamp(0.0, bh);
        let bottom = y1.max(y2).clamp(0.0, bh);
        if right <= left || bottom <= top {
            return None;
        }
        Some((left, top, right - left, bottom - top))
    }

    pub fn selected_local_paths(&self) -> Vec<PathBuf> {
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        tab.model
            .pane
            .selected_entries()
            .into_iter()
            .filter_map(|e| e.location.as_local_path().map(|p| p.to_path_buf()))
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

/// What a marquee drag started with, copied out of `MarqueeState` for one pointer move.
struct MarqueeDrag {
    tab_id: Uuid,
    origin_x: f32,
    origin_content_y: f32,
    additive: bool,
    initial_selection: Vec<usize>,
}

/// Scrolls the list 18 px toward the pointer when it is above or below the viewport
/// (`content_h` tall content) and returns the scroll offset now in effect.
fn auto_scroll_marquee(handle: &UniformListScrollHandle, pointer_y: f32, content_h: f32) -> f32 {
    let state = handle.0.borrow();
    let bounds = state.base_handle.bounds();
    let (top, height): (f32, f32) = (bounds.origin.y.into(), bounds.size.height.into());
    let offset = state.base_handle.offset();
    let scroll_y: f32 = offset.y.into();
    let max_scroll = (content_h - height).max(0.0);
    let next = if pointer_y < top && scroll_y < 0.0 {
        (scroll_y + 18.0).min(0.0)
    } else if pointer_y > top + height && -scroll_y < max_scroll {
        (scroll_y - 18.0).max(-max_scroll)
    } else {
        return scroll_y;
    };
    state.base_handle.set_offset(Point {
        x: offset.x,
        y: px(next),
    });
    next
}

/// Selects the marquee's hits (display rows in lists, items in Grid), on top of the selection
/// the drag started with when it is additive.
fn select_marquee_hits(
    pane: &mut PaneModel,
    view_mode: ViewMode,
    raw_hits: Vec<usize>,
    drag: MarqueeDrag,
) {
    let hits: Vec<usize> = if view_mode == ViewMode::Grid {
        raw_hits
    } else {
        raw_hits
            .into_iter()
            .filter_map(|display_row| match pane.details_rows.get(display_row) {
                Some(&DetailsDisplayRow::Entry(vis_idx)) => Some(vis_idx),
                _ => None,
            })
            .collect()
    };
    let total = pane.filtered_indices.len();
    let selection = &mut pane.selection;
    selection.selected.clear();
    if drag.additive {
        selection.selected.extend(
            drag.initial_selection
                .into_iter()
                .filter(|&idx| idx < total),
        );
    }
    selection.selected.extend(hits.iter().copied());
    selection.anchor = selection.selected.iter().next().copied();
    selection.cursor = hits.last().copied().or(selection.anchor);
    pane.recompute_selection_bytes();
}

pub(super) struct MarqueeRect {
    pub(super) left: f32,
    pub(super) top: f32,
    pub(super) right: f32,
    pub(super) bottom: f32,
}

/// Computes which visible item indices intersect a marquee selection rectangle in list-content
/// coordinates (supports dragging in any direction across Details, Compact, and Grid views).
pub(super) fn compute_marquee_hits(
    view_mode: ViewMode,
    total: usize,
    grid_cols: usize,
    row_h: f32,
    bounds_w: f32,
    row_x_bounds: (f32, f32),
    rect: MarqueeRect,
) -> Vec<usize> {
    if total == 0 || row_h <= 0.0 || bounds_w <= 0.0 || rect.right <= 0.0 || rect.left >= bounds_w {
        return Vec::new();
    }
    if view_mode == ViewMode::Grid {
        grid_marquee_hits(total, grid_cols.max(1), row_h, bounds_w, &rect)
    } else {
        list_marquee_hits(total, row_h, row_x_bounds, &rect)
    }
}

/// The list rows (of `total`, `row_h` tall, covering `row_x_bounds`) `rect` touches.
fn list_marquee_hits(
    total: usize,
    row_h: f32,
    (row_left, row_right): (f32, f32),
    rect: &MarqueeRect,
) -> Vec<usize> {
    let max_y = (total as f32) * row_h;
    if rect.right <= row_left || rect.left >= row_right || rect.bottom <= 0.0 || rect.top >= max_y {
        return Vec::new();
    }
    let first = (rect.top.max(0.0) / row_h).floor() as usize;
    let last = ((rect.bottom - 0.01).max(0.0) / row_h).floor() as usize;
    (first..=last.min(total - 1)).collect()
}

/// The Grid items (of `total`, in `cols` columns of `row_h` tall cards) `rect` touches; a card
/// has a 4 px margin and the grid a side padding.
fn grid_marquee_hits(
    total: usize,
    cols: usize,
    row_h: f32,
    bounds_w: f32,
    rect: &MarqueeRect,
) -> Vec<usize> {
    let total_rows = total.div_ceil(cols);
    let max_y = (total_rows as f32) * row_h;
    if rect.bottom <= 0.0 || rect.top >= max_y {
        return Vec::new();
    }
    let pad_x = 12.0_f32.min(bounds_w * 0.1);
    let inner_w = (bounds_w - pad_x * 2.0).max(1.0);
    let cell_w = inner_w / (cols as f32);
    let first_row = (rect.top.max(0.0) / row_h).floor() as usize;
    let last_row = ((rect.bottom - 0.01).max(0.0) / row_h)
        .floor()
        .min((total_rows - 1) as f32) as usize;

    let card_hit = |row: usize, col: usize| {
        let card_top = (row as f32) * row_h + 4.0;
        let card_bottom = ((row + 1) as f32) * row_h - 4.0;
        let card_left = pad_x + (col as f32) * cell_w + 4.0;
        let card_right = pad_x + ((col + 1) as f32) * cell_w - 4.0;
        let misses_row = rect.bottom <= card_top || rect.top >= card_bottom;
        !misses_row && rect.right > card_left && rect.left < card_right
    };
    (first_row..=last_row)
        .flat_map(|row| (0..cols).map(move |col| (row, col)))
        // Positions only grow, so the first past the last item ends the scan.
        .take_while(|&(row, col)| row * cols + col < total)
        .filter(|&(row, col)| card_hit(row, col))
        .map(|(row, col)| row * cols + col)
        .collect()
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
                resize.start_modified,
                resize.start_type,
                resize.start_size,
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
            (next_name, next_mod, resize.start_type, resize.start_size)
        }
        ColumnDivider::Type => {
            let other_sec = vis_mod + vis_size;
            let max_type =
                (resize.pane_avail_cols - DETAILS_DRAG_MIN_NAME_PX - other_sec).clamp(76.0, 420.0);
            let next_type = (resize.start_type + dx).clamp(76.0, max_type);
            let overflow =
                (resize.start_name + next_type + other_sec - resize.pane_avail_cols).max(0.0);
            let next_name = (resize.start_name - overflow).max(DETAILS_DRAG_MIN_NAME_PX);
            (
                next_name,
                resize.start_modified,
                next_type,
                resize.start_size,
            )
        }
        ColumnDivider::Size => {
            let other_sec = vis_mod + vis_type;
            let max_size =
                (resize.pane_avail_cols - DETAILS_DRAG_MIN_NAME_PX - other_sec).clamp(68.0, 300.0);
            let next_size = (resize.start_size + dx).clamp(68.0, max_size);
            let overflow =
                (resize.start_name + next_size + other_sec - resize.pane_avail_cols).max(0.0);
            let next_name = (resize.start_name - overflow).max(DETAILS_DRAG_MIN_NAME_PX);
            (
                next_name,
                resize.start_modified,
                resize.start_type,
                next_size,
            )
        }
    };

    (
        next_name.round() as u16,
        next_mod.round() as u16,
        next_type.round() as u16,
        next_size.round() as u16,
    )
}

/// Updates a pane's `SelectionSet` on primary mouse-down over `vis_idx`.
///
/// Returns `true` when `vis_idx` was already part of a multi-selection (`len() > 1`) with no
/// modifier keys held, meaning the collapse to `select_only(vis_idx)` must be deferred until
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
