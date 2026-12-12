//! Ungrouped Grid row movement.

use super::filter_tests::pane_listing;
use super::*;

fn grid_pane(names: &[&str]) -> PaneModel {
    let mut pane = pane_listing(names, false);
    pane.view_mode = ViewMode::Grid;
    pane
}

fn name_at(pane: &PaneModel, index: Option<usize>) -> Option<&str> {
    index
        .and_then(|index| pane.visible_entry(index))
        .map(|entry| entry.name.as_str())
}

#[test]
fn without_a_cursor_down_starts_first_and_up_starts_last() {
    let pane = grid_pane(&["a", "b", "c", "d", "e"]);
    assert_eq!(name_at(&pane, pane.grid_rows_from_cursor(1, 3)), Some("a"));
    assert_eq!(name_at(&pane, pane.grid_rows_from_cursor(-1, 3)), Some("e"));
}

#[test]
fn a_partial_last_row_clamps_to_its_last_item() {
    let mut pane = grid_pane(&["a", "b", "c", "d", "e", "f", "g"]);
    pane.selection.select_only(2);
    assert_eq!(name_at(&pane, pane.grid_rows_from_cursor(1, 3)), Some("f"));
    assert_eq!(name_at(&pane, pane.grid_rows_from_cursor(2, 3)), Some("g"));
}

#[test]
fn movement_clamps_at_the_top_and_bottom_rows() {
    let mut pane = grid_pane(&["a", "b", "c", "d", "e", "f", "g", "h", "i"]);
    pane.selection.select_only(4);
    assert_eq!(
        name_at(&pane, pane.grid_rows_from_cursor(-15, 3)),
        Some("b")
    );
    assert_eq!(name_at(&pane, pane.grid_rows_from_cursor(15, 3)), Some("h"));
}

#[test]
fn filtered_results_move_within_the_filtered_list() {
    let mut pane = grid_pane(&["skip-a", "keep-a", "skip-b", "keep-b", "keep-c"]);
    pane.set_quick_filter("keep".into());
    pane.selection.select_only(0);
    assert_eq!(
        name_at(&pane, pane.grid_rows_from_cursor(1, 2)),
        Some("keep-c")
    );
}

#[test]
fn empty_and_fully_filtered_listings_have_no_target() {
    let empty = grid_pane(&[]);
    assert_eq!(empty.grid_rows_from_cursor(1, 3), None);
    assert_eq!(empty.grid_rows_from_cursor(-1, 3), None);

    let mut filtered = grid_pane(&["apple", "banana"]);
    filtered.set_quick_filter("zzz".into());
    assert_eq!(filtered.grid_rows_from_cursor(1, 3), None);
    assert_eq!(filtered.grid_rows_from_cursor(-1, 3), None);
}
