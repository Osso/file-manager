//! Pane sizing and row metrics.

use super::*;
use gpui_kit::point;

impl Workspace {
    /// Estimates the available inner width (in logical px) of the explorer pane for
    /// responsive Grid column counts.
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

    /// Computes responsive column count for Grid view based on the window width.
    pub fn grid_view_columns(&self) -> usize {
        let inner = (self.estimated_pane_width() - 24.0).max(160.0);
        let cell = f32::from(self.settings.grid_item_size.clamp(80, 180)) + 26.0;
        ((inner / cell).floor() as usize).clamp(2, 12)
    }

    /// Returns the live measured width (in logical px) of the pane, falling back to
    /// `estimated_pane_width` before the list's first layout pass.
    pub fn measured_pane_width(&self) -> f32 {
        let Some(tab) = self.active_tab() else {
            return self.estimated_pane_width();
        };
        let measured_w: f32 = tab
            .ui
            .scroll_handle
            .0
            .borrow()
            .base_handle
            .bounds()
            .size
            .width
            .into();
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
        let viewport = tab.ui.scroll_handle.0.borrow().base_handle.bounds();
        let corner = viewport.origin + point(px(24.), px(8.));
        let Some(idx) = idx else {
            return corner;
        };
        let pane = &tab.model.pane;
        let view_mode = pane.view_mode.for_location(&pane.location);
        let cols = self.grid_view_columns().max(1);
        let row = pane.list_row_of(view_mode, idx, cols);
        let (row_h, x) = match view_mode {
            ViewMode::Details => (self.details_row_height(), Some(24.)),
            ViewMode::Compact | ViewMode::Columns => (self.compact_row_height(), Some(24.)),
            ViewMode::Grid => {
                let cell = f32::from(self.settings.grid_item_size.clamp(80, 180)) + 26.0;
                let col = grid_column_of(pane, idx, cols);
                (
                    self.grid_row_height(),
                    col.map(|col| 36. + col as f32 * cell),
                )
            }
        };
        let row_top = if view_mode == ViewMode::Grid && pane.group_by != GroupBy::None {
            tab.ui.grouped_grid.bounds_for_item(row).map(|b| b.origin.y)
        } else {
            let offset = tab.ui.scroll_handle.0.borrow().base_handle.offset().y;
            Some(viewport.origin.y + offset + px(row as f32 * row_h))
        };
        let below_row = row_top.map(|top| top + px(row_h));
        match (
            x,
            below_row.filter(|&y| y > viewport.origin.y && y <= viewport.bottom()),
        ) {
            (Some(x), Some(y)) => point(viewport.origin.x + px(x), y),
            _ => corner,
        }
    }
}

/// The Grid column of visible entry `idx`: groups start their own rows.
fn grid_column_of(pane: &PaneModel, idx: usize, cols: usize) -> Option<usize> {
    if pane.group_by == GroupBy::None {
        return Some(idx % cols);
    }
    pane.build_grid_display_rows(cols)
        .iter()
        .find_map(|row| match row {
            GridDisplayRow::Entries(items) => items.iter().position(|&i| i == idx),
            GridDisplayRow::GroupHeader { .. } => None,
        })
}

impl TabUiState {
    /// Scrolls the list row holding visible entry `idx` into view; `grid_cols` is the current
    /// Grid column count ([`Workspace::grid_view_columns`]).
    /// Scrolls the cursor item into view after the list was rebuilt (sort, filter, hidden
    /// files, grouping, view switch).
    pub(super) fn reveal_cursor(&self, grid_cols: usize) {
        if let Some(idx) = self.model.pane.selection.cursor {
            self.scroll_selection_to_item(idx, grid_cols, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn scroll_selection_to_item(
        &self,
        idx: usize,
        grid_cols: usize,
        strategy: ScrollStrategy,
    ) {
        let pane = &self.model.pane;
        let view_mode = pane.view_mode.for_location(&pane.location);
        let row = pane.list_row_of(view_mode, idx, grid_cols);
        if view_mode == ViewMode::Grid && pane.group_by != GroupBy::None {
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
