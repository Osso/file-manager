//! Grid row movement (ungrouped, and grouped by type).

use super::filter_tests::pane_listing;
use super::*;
use crate::entry::FileKind;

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

fn grouped_grid() -> PaneModel {
    // Folders (2) / Images (4) / Files (5) at 3 columns:
    //   [dir-a dir-b] [img-a img-b img-c] [img-d] [file-a file-b file-c] [file-d file-e]
    let mut pane = grid_pane(&[
        "dir-a", "dir-b", "file-a", "file-b", "file-c", "file-d", "file-e", "img-a", "img-b",
        "img-c", "img-d",
    ]);
    for entry in &mut pane.entries {
        entry.kind = if entry.name.starts_with("dir-") {
            FileKind::Folder
        } else if entry.name.starts_with("img-") {
            FileKind::Image
        } else {
            FileKind::Other
        };
    }
    pane.set_group_by(GroupBy::Type);

    pane
}

#[test]
fn grouped_grid_moves_across_short_rows_and_headers() {
    let mut pane = grouped_grid();
    for (cursor, step, expected) in [
        (1, 1, "img-b"),
        (1, 2, "img-d"),
        (8, 15, "file-e"),
        (8, -1, "img-d"),
        (8, -2, "img-c"),
        (6, -15, "dir-a"),
    ] {
        pane.selection.select_only(cursor);
        let target = pane.grid_rows_from_cursor(step, 3);
        assert_eq!(name_at(&pane, target), Some(expected), "{cursor} by {step}");
    }
}

#[test]
fn scroll_targets_count_headers_and_partial_rows() {
    let pane = grouped_grid();

    // List rows count each header: header, folders, header, images x2, header, files x2.
    assert_eq!(pane.list_row_of(ViewMode::Grid, 0, 3), 1);
    assert_eq!(pane.list_row_of(ViewMode::Grid, 2, 3), 3);
    assert_eq!(pane.list_row_of(ViewMode::Grid, 5, 3), 4);
    assert_eq!(pane.list_row_of(ViewMode::Grid, 10, 3), 7);
    // Details and Compact give every entry its own row, headers included.
    for mode in [ViewMode::Details, ViewMode::Compact] {
        assert_eq!(pane.list_row_of(mode, 5, 3), 7);
        assert_eq!(pane.list_row_of(mode, 10, 3), 13);
    }
}

#[test]
fn grid_tiles_start_each_group_on_a_new_row() {
    use GridDisplayRow::{Entries, GroupHeader};
    let pane = grouped_grid();
    let rows = pane.build_grid_display_rows(3);
    let folders = GroupHeader {
        label: "Folders",
        count: 2,
    };
    let images = GroupHeader {
        label: "Images",
        count: 4,
    };
    let files = GroupHeader {
        label: "Files",
        count: 5,
    };
    assert_eq!(rows[..2], [folders, Entries(vec![0, 1])]);
    assert_eq!(
        rows[2..5],
        [images, Entries(vec![2, 3, 4]), Entries(vec![5])]
    );
    assert_eq!(
        rows[5..],
        [files, Entries(vec![6, 7, 8]), Entries(vec![9, 10])]
    );

    let flat = grid_pane(&["a", "b", "c"]);
    assert_eq!(
        flat.build_grid_display_rows(2),
        [Entries(vec![0, 1]), Entries(vec![2])]
    );
    assert_eq!(flat.build_grid_display_rows(0).len(), 3);
}

#[test]
fn grouped_grid_match_tracks_layout_not_names_or_selection() {
    let mut pane = grouped_grid();
    let rows_at_3 = pane.build_grid_display_rows(3);
    for entry in &mut pane.entries {
        entry.name.insert_str(0, "renamed-");
    }
    pane.selection.select_only(4);
    pane.rebuild_filter();
    assert!(pane.grouped_grid_matches(&rows_at_3, 3));
    // Files still take 2 rows at 4 columns, but split 4+1 instead of 3+2.
    pane.set_quick_filter("file-".into());
    let files = pane.build_grid_display_rows(3);
    assert!(!pane.grouped_grid_matches(&files, 4));
    // At 8 columns every group fits in one row, as it does at 9.
    let rows_at_8 = pane.build_grid_display_rows(8);
    assert!(pane.grouped_grid_matches(&rows_at_8, 9));
}

#[test]
fn grouped_grid_match_invalidates_on_removed_group_and_changed_header_counts() {
    let mut pane = grouped_grid();
    let rows = pane.build_grid_display_rows(3);

    pane.set_quick_filter("img-".into());
    assert!(!pane.grouped_grid_matches(&rows, 3));

    let images = pane.build_grid_display_rows(3);
    for entry in &mut pane.entries {
        if entry.kind == FileKind::Image {
            entry.kind = FileKind::Video;
        }
    }
    pane.rebuild_filter();
    assert!(
        !pane.grouped_grid_matches(&images, 3),
        "same count, new label"
    );

    let videos = pane.build_grid_display_rows(3);
    pane.entries.retain(|entry| entry.name != "img-d");
    pane.rebuild_filter();
    assert!(
        !pane.grouped_grid_matches(&videos, 3),
        "same label, new count"
    );
}
