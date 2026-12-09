//! Responsive Details column layout and its tests.

pub const LIST_MARQUEE_GUTTER_PX: f32 = 44.0;
pub const DETAILS_DRAG_MIN_NAME_PX: f32 = 96.0;
const DETAILS_MIN_NAME_PX: f32 = 160.0;
const DETAILS_MIN_MODIFIED_PX: f32 = 118.0;
const DETAILS_MIN_TYPE_PX: f32 = 84.0;
const DETAILS_MIN_SIZE_PX: f32 = 72.0;
const DETAILS_ROW_CHROME_PX: f32 = 26.0;

/// Responsive column visibility and pixel widths for Details view.
///
/// Columns lay out sequentially from left to right, leaving at least
/// `min_gutter_w` of empty breathing space to the right of the last visible column. Shrinking any
/// column shifts trailing columns leftward and expands `gutter_w` for marquee selection and folder
/// background context menus.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetailsColumnLayout {
    pub show_modified: bool,
    pub show_type: bool,
    pub show_size: bool,
    pub name_w: f32,
    pub mod_w: f32,
    pub type_w: f32,
    pub size_w: f32,
    pub total_cols_w: f32,
    pub avail_w: f32,
    pub min_gutter_w: f32,
    pub gutter_w: f32,
}

pub fn compute_details_column_layout(
    pane_width: f32,
    pref_name: Option<f32>,
    pref_mod: f32,
    pref_type: f32,
    pref_size: f32,
) -> DetailsColumnLayout {
    let avail = (pane_width - DETAILS_ROW_CHROME_PX).max(100.0);
    let eff_min_name = pref_name
        .map(|w| w.clamp(DETAILS_DRAG_MIN_NAME_PX, DETAILS_MIN_NAME_PX))
        .unwrap_or(DETAILS_MIN_NAME_PX);
    let finish = |min_name: f32, [mod_w, type_w, size_w]: [f32; 3], min_gutter_w: f32| {
        details_layout(
            avail,
            pref_name,
            min_name,
            [mod_w, type_w, size_w],
            min_gutter_w,
        )
    };

    // Step 0: everything at its preferred width.
    let prefs = [pref_mod, pref_type, pref_size];
    if avail >= eff_min_name + prefs.iter().sum::<f32>() + LIST_MARQUEE_GUTTER_PX {
        return finish(eff_min_name, prefs, LIST_MARQUEE_GUTTER_PX);
    }

    let min_mod = pref_mod.min(DETAILS_MIN_MODIFIED_PX);
    let min_type = pref_type.min(DETAILS_MIN_TYPE_PX);
    let min_size = pref_size.min(DETAILS_MIN_SIZE_PX);

    // Step 1: keep all 4 columns with a smaller gutter, compressing the secondary columns
    // toward their readable minimums while preserving `eff_min_name` for Name.
    let compact_gutter = 24.0;
    if avail >= eff_min_name + min_mod + min_type + min_size + compact_gutter {
        let budget = avail - eff_min_name - compact_gutter;
        let widths = compress_widths([min_mod, min_type, min_size], prefs, budget);
        return finish(eff_min_name, widths, compact_gutter);
    }

    // Step 2: hide `Type` first when a side panel leaves limited width.
    let mod_size_gutter = 20.0;
    if avail >= eff_min_name + min_mod + min_size + mod_size_gutter {
        let budget = avail - eff_min_name - mod_size_gutter;
        let widths = compress_widths([min_mod, 0.0, min_size], [pref_mod, 0.0, pref_size], budget);
        return finish(eff_min_name, widths, mod_size_gutter);
    }

    // Step 3: hide `Date Modified`, keeping `Name` + `Size`.
    let size_gutter = 16.0;
    if avail >= eff_min_name + min_size + size_gutter {
        let size_w = pref_size
            .min((avail - eff_min_name - size_gutter).max(min_size))
            .floor();
        return finish(eff_min_name, [0.0, 0.0, size_w], size_gutter);
    }

    // Step 4: ultra-narrow — `Name` only.
    finish(60.0, [0.0; 3], 12.0)
}

/// Interpolates each column between its minimum and preferred width by the same fraction, so
/// together they fit `budget` (clamped to all-minimum / all-preferred).
fn compress_widths(min: [f32; 3], pref: [f32; 3], budget: f32) -> [f32; 3] {
    let min_sum: f32 = min.iter().sum();
    let pref_sum: f32 = pref.iter().sum();
    let extra = (budget.max(0.0) - min_sum).max(0.0);
    let t = (extra / (pref_sum - min_sum).max(1.0)).clamp(0.0, 1.0);
    std::array::from_fn(|i| (min[i] + (pref[i] - min[i]) * t).floor())
}

/// Gives Name the remaining width (a dragged Name width is honored down to the drag minimum, or
/// `min_name` when smaller) and shows each secondary column whose width is non-zero.
fn details_layout(
    avail: f32,
    pref_name: Option<f32>,
    min_name: f32,
    [mod_w, type_w, size_w]: [f32; 3],
    min_gutter_w: f32,
) -> DetailsColumnLayout {
    let max_name = (avail - mod_w - type_w - size_w - min_gutter_w)
        .max(min_name)
        .floor();
    let name_w = pref_name
        .map_or(max_name, |w| {
            w.clamp(DETAILS_DRAG_MIN_NAME_PX.min(min_name), max_name)
        })
        .floor();
    let total_cols_w = name_w + mod_w + type_w + size_w;
    DetailsColumnLayout {
        show_modified: mod_w > 0.0,
        show_type: type_w > 0.0,
        show_size: size_w > 0.0,
        name_w,
        mod_w,
        type_w,
        size_w,
        total_cols_w,
        avail_w: avail,
        min_gutter_w,
        gutter_w: (avail - total_cols_w).max(min_gutter_w),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_layout_preserves_name_space_and_hides_secondary_columns_when_narrow() {
        // Wide single pane (auto-fit Name) shows all 4 columns and reserves minimum right gutter.
        let wide = compute_details_column_layout(1000.0, None, 164.0, 144.0, 106.0);
        assert!(wide.show_modified && wide.show_type && wide.show_size);
        assert_eq!(wide.mod_w, 164.0);
        assert_eq!(wide.type_w, 144.0);
        assert_eq!(wide.size_w, 106.0);
        assert_eq!(wide.gutter_w, LIST_MARQUEE_GUTTER_PX);
        assert_eq!(
            wide.total_cols_w + wide.gutter_w,
            1000.0 - DETAILS_ROW_CHROME_PX
        );

        // Shrinking Name shifts trailing columns leftward and expands right-side empty space.
        let shrunk = compute_details_column_layout(1000.0, Some(240.0), 164.0, 144.0, 106.0);
        assert!(shrunk.show_modified && shrunk.show_type && shrunk.show_size);
        assert_eq!(shrunk.name_w, 240.0);
        assert_eq!(shrunk.mod_w, 164.0);
        assert_eq!(shrunk.type_w, 144.0);
        assert_eq!(shrunk.size_w, 106.0);
        assert_eq!(shrunk.total_cols_w, 654.0);
        assert_eq!(shrunk.gutter_w, 1000.0 - DETAILS_ROW_CHROME_PX - 654.0);
        assert!(shrunk.gutter_w > LIST_MARQUEE_GUTTER_PX);

        // Excessive Name width clamps so right-side empty space never drops below the minimum.
        let clamped = compute_details_column_layout(1000.0, Some(900.0), 164.0, 144.0, 106.0);
        assert_eq!(clamped.gutter_w, LIST_MARQUEE_GUTTER_PX);
        assert_eq!(clamped.name_w, wide.name_w);

        // A medium pane compresses secondary columns while preserving >= 160px for Name.
        let mid = compute_details_column_layout(500.0, None, 164.0, 144.0, 106.0);
        assert!(mid.show_modified && mid.show_type && mid.show_size);
        assert!(mid.name_w >= DETAILS_MIN_NAME_PX);

        // A narrow pane + Sidebar hides Type first so Name stays legible.
        let narrow = compute_details_column_layout(420.0, None, 164.0, 144.0, 106.0);
        assert!(narrow.show_modified && !narrow.show_type && narrow.show_size);
        assert!(narrow.name_w >= DETAILS_MIN_NAME_PX);

        // Very narrow pane hides Date Modified too, keeping Name + Size.
        let very_narrow = compute_details_column_layout(310.0, None, 164.0, 144.0, 106.0);
        assert!(!very_narrow.show_modified && !very_narrow.show_type && very_narrow.show_size);
        assert!(very_narrow.name_w >= DETAILS_MIN_NAME_PX);

        // Ultra-narrow pane renders Name only.
        let tiny = compute_details_column_layout(220.0, None, 164.0, 144.0, 106.0);
        assert!(!tiny.show_modified && !tiny.show_type && !tiny.show_size);
    }
}
