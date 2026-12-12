//! Pane sizing and row metrics.

use super::*;
use gpui_kit::point;

/// The row has 12 px padding on each side. Tiles have 8 px padding and a 1 px
/// border on each side. Only adjacent tiles need a gap, not the last tile.
pub(super) fn grid_columns(pane_width: f32, item_size: u16) -> usize {
    let gap = 8.0;
    let tile = f32::from(item_size.clamp(80, 180)) + 2.0 * (8.0 + 1.0);
    let inner = pane_width - 2.0 * 12.0;
    (((inner + gap) / (tile + gap)).floor() as usize).clamp(2, 12)
}

impl Workspace {
    /// The initial pane width before the first list layout.
    pub fn estimated_pane_width(&self) -> f32 {
        let mut width = self
            .last_window_geometry
            .as_ref()
            .map(|g| g.width)
            .unwrap_or(1280.0)
            .max(640.0);
        if self.settings.show_sidebar {
            width -= 256.0;
        }
        width.max(260.0)
    }

    /// Multiplier of the chosen interface size (`0.85..=1.3`).
    #[inline]
    pub fn ui_scale_factor(&self) -> f32 {
        self.settings.interface_size.scale()
    }

    /// A fixed control dimension, in logical pixels, scaled by the interface size.
    #[inline]
    pub fn ui_px(&self, base: f32) -> Pixels {
        px((base * self.ui_scale_factor()).round())
    }

    /// Corner radius of controls and rows: the theme `radius`, scaled by the interface size.
    #[inline]
    pub fn radius(&self) -> Pixels {
        self.ui_px(f32::from(self.settings.radius))
    }

    /// Scaled Details row height in logical pixels (matches `views.rs` & marquee hit-testing).
    #[inline]
    pub fn details_row_height(&self) -> f32 {
        (32.0 * self.ui_scale_factor()).round().clamp(26.0, 48.0)
    }

    /// Scaled Compact row height in logical pixels (matches `views.rs` & marquee hit-testing).
    #[inline]
    pub fn compact_row_height(&self) -> f32 {
        (28.0 * self.ui_scale_factor()).round().clamp(22.0, 42.0)
    }

    /// Grid row height in logical pixels: `settings.grid_item_size`, plus room for the name and
    /// subtitle lines, whose text follows the interface size.
    #[inline]
    pub fn grid_row_height(&self) -> f32 {
        (f32::from(self.settings.grid_item_size.clamp(80, 180)) + 28.0 * self.ui_scale_factor())
            .round()
    }

    /// Rendering, keyboard navigation and marquee selection use the same tile count.
    pub fn grid_view_columns(&self) -> usize {
        grid_columns(self.measured_pane_width(), self.settings.grid_item_size)
    }

    /// Returns the live measured width (in logical px) of the pane, falling back to
    /// `estimated_pane_width` before the list's first layout pass.
    pub fn measured_pane_width(&self) -> f32 {
        let Some(tab) = self.active_tab() else {
            return self.estimated_pane_width();
        };
        let measured_w: f32 = tab.list_viewport().size.width.into();
        if measured_w > 60.0 {
            measured_w
        } else {
            self.estimated_pane_width()
        }
    }

    /// Returns the clamped `(name, modified, type, size)` column widths for Details view.
    /// `name` is `None` when `details_col_name == 0` (auto-fit to remaining pane width).
    pub fn details_column_widths(&self) -> (Option<f32>, f32, f32, f32) {
        let name = (self.settings.details_col_name > 0).then(|| {
            f32::from(self.settings.details_col_name).clamp(DETAILS_DRAG_MIN_NAME_PX, 2000.0)
        });
        (
            name,
            f32::from(self.settings.details_col_modified).clamp(96.0, 420.0),
            f32::from(self.settings.details_col_type).clamp(76.0, 420.0),
            f32::from(self.settings.details_col_size).clamp(68.0, 300.0),
        )
    }
}

impl Workspace {
    /// Where a menu opened from the keyboard goes: under row `idx` (near its item in Grid)
    /// when that row is in view, else the list's top-left corner.
    pub(super) fn keyboard_menu_position(&self, idx: Option<usize>) -> Point<Pixels> {
        let Some(tab) = self.active_tab() else {
            return Point::default();
        };
        let pane = &tab.model.pane;
        let mode = pane.view_mode.for_location(&pane.location);
        let viewport = tab.list_viewport();
        let corner = viewport.origin + point(px(24.), px(8.));
        let Some(idx) = idx else {
            return corner;
        };
        let cols = self.grid_view_columns();
        let cell = if tab.has_grouped_grid() {
            grouped_grid_cell(&tab.ui, idx)
        } else {
            let row = pane.list_row_of(mode, idx, cols);
            let height = match mode {
                ViewMode::Details => self.details_row_height(),
                ViewMode::Compact | ViewMode::Columns => self.compact_row_height(),
                ViewMode::Grid => self.grid_row_height(),
            };
            let offset = tab.ui.scroll_handle.0.borrow().base_handle.offset().y;
            let bottom = viewport.top() + offset + px((row + 1) as f32 * height);
            Some((idx % cols, bottom))
        };
        let Some((column, bottom)) = cell else {
            return corner;
        };
        if bottom <= viewport.top() || bottom > viewport.bottom() {
            return corner;
        }
        let x = if mode == ViewMode::Grid {
            viewport.left() + viewport.size.width * ((column as f32 + 0.25) / cols as f32)
        } else {
            corner.x
        };
        point(x, bottom)
    }
}

/// The column and measured row bottom of an entry in the last grouped Grid layout.
fn grouped_grid_cell(ui: &PaneUiState, idx: usize) -> Option<(usize, Pixels)> {
    let rows = ui.grouped_grid_rows.borrow();
    rows.iter().enumerate().find_map(|(row, entries)| {
        let GridDisplayRow::Entries(items) = entries else {
            return None;
        };
        let column = items.iter().position(|&i| i == idx)?;
        let bounds = ui.grouped_grid.bounds_for_item(row)?;
        Some((column, bounds.bottom()))
    })
}

impl TabUiState {
    fn has_grouped_grid(&self) -> bool {
        let pane = &self.model.pane;
        pane.view_mode.for_location(&pane.location) == ViewMode::Grid
            && pane.group_by != GroupBy::None
    }

    fn list_viewport(&self) -> Bounds<Pixels> {
        if self.has_grouped_grid() {
            self.ui.grouped_grid.viewport_bounds()
        } else {
            self.ui.scroll_handle.0.borrow().base_handle.bounds()
        }
    }

    /// Scrolls the cursor item into view after the list was rebuilt (sort, filter, hidden
    /// files, grouping, view switch).
    pub(super) fn reveal_cursor(&self, grid_cols: usize) {
        if let Some(idx) = self.model.pane.selection.cursor {
            self.scroll_selection_to_item(idx, grid_cols, ScrollStrategy::Nearest);
        }
    }

    /// Scrolls the row holding visible entry `idx` into view.
    pub(super) fn scroll_selection_to_item(
        &self,
        idx: usize,
        grid_cols: usize,
        strategy: ScrollStrategy,
    ) {
        let pane = &self.model.pane;
        let view_mode = pane.view_mode.for_location(&pane.location);
        let row = pane.list_row_of(view_mode, idx, grid_cols);
        if self.has_grouped_grid() {
            reveal_list_row(&self.ui.grouped_grid, row);
        } else {
            self.ui.scroll_handle.scroll_to_item(row, strategy);
        }
    }
}

/// Scrolls `row` into view: minimally when it was laid out recently, otherwise to the top
/// (the heights of never-measured rows are unknown).
fn reveal_list_row(list: &ListState, row: usize) {
    if list.bounds_for_item(row).is_some() {
        list.scroll_to_reveal_item(row);
    } else {
        list.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: px(0.),
        });
    }
}
