//! Pane sizing and row metrics.

use super::*;

impl Workspace {
    /// Estimates the available inner width (in logical px) of a single explorer pane for
    /// responsive Home and Grid column counts.
    pub fn estimated_pane_width(&self, split_enabled: bool) -> f32 {
        let mut width = self
            .last_window_geometry
            .as_ref()
            .map(|g| g.width)
            .unwrap_or(1280.0)
            .max(640.0);
        if self.settings.show_sidebar {
            width -= 256.0;
        }
        if self.settings.show_inspector {
            width -= 320.0;
        }
        if split_enabled {
            width *= 0.5;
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

    /// Corner radius of panels, popovers, cards and modals: the theme `row_radius`, scaled by
    /// the interface size.
    #[inline]
    pub fn radius_lg(&self) -> Pixels {
        self.ui_px(f32::from(self.settings.row_radius))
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

    /// Grid row height in logical pixels derived from `settings.grid_item_size`.
    #[inline]
    pub fn grid_row_height(&self) -> f32 {
        (f32::from(self.settings.grid_item_size.clamp(80, 180)) + 28.0).round()
    }

    /// Computes responsive column count for Grid view based on window & split layout.
    pub fn grid_view_columns(&self, split_enabled: bool) -> usize {
        let inner = (self.estimated_pane_width(split_enabled) - 24.0).max(160.0);
        let cell = f32::from(self.settings.grid_item_size.clamp(80, 180)) + 26.0;
        ((inner / cell).floor() as usize).clamp(2, 12)
    }

    /// Returns the live measured width (in logical px) of `side`, falling back to
    /// `estimated_pane_width` before the list's first layout pass.
    pub fn measured_pane_width(&self, side: PaneSide) -> f32 {
        let Some(tab) = self.active_tab() else {
            return self.estimated_pane_width(false);
        };
        let measured_w: f32 = tab
            .pane_ui(side)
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
            self.estimated_pane_width(tab.model.split_enabled)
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

impl TabUiState {
    pub(super) fn scroll_selection_to_item(
        &self,
        side: PaneSide,
        idx: usize,
        strategy: ScrollStrategy,
    ) {
        let view_mode = self.model.pane(side).view_mode;
        let scroll_idx = selection_scroll_index(view_mode, self.model.split_enabled, idx);
        self.pane_ui(side)
            .scroll_handle
            .scroll_to_item(scroll_idx, strategy);
    }
}

pub(super) fn selection_scroll_index(
    view_mode: ViewMode,
    split_enabled: bool,
    idx: usize,
) -> usize {
    if view_mode == ViewMode::Grid {
        let cols = if split_enabled { 4 } else { 6 };
        idx / cols
    } else {
        idx
    }
}
