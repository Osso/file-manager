//! The quick filter.

use super::*;
use crate::entry::EntryFlags;
use crate::entry::FileKind;
use crate::location::SearchScope;

/// A pane at /data listing `names`, each a folder or (with `folders` false) a 1-byte file.
pub(super) fn pane_listing(names: &[&str], folders: bool) -> PaneModel {
    let mut pane = PaneModel::new(Location::local("/data"), ViewMode::Details, false);
    let (flags, kind, size) = if folders {
        (EntryFlags::IS_DIR, FileKind::Folder, None)
    } else {
        (EntryFlags::empty(), FileKind::Other, Some(1))
    };
    pane.set_entries(
        names
            .iter()
            .map(|name| FileEntry {
                name: (*name).into(),
                extension: String::new(),
                location: Location::local(format!("/data/{name}")),
                size,
                modified_secs: 0,
                created_secs: 0,
                flags,
                kind,
                type_label: if folders { "Folder" } else { "File" }.into(),
                preview_stamp: Default::default(),
            })
            .collect(),
    );
    pane
}

/// A filter that hides the selection leaves nothing selected: Delete or F2 next must not act on
/// a file the user did not pick (here apricot, now where cherry was).
#[test]
fn a_selection_the_filter_hides_is_dropped_not_replaced() {
    let mut pane = pane_listing(&["apple", "apricot", "banana", "cherry"], false);
    pane.selection.select_only(3);
    pane.set_quick_filter("ap".into());
    assert!(pane.selected_entries().is_empty());
    assert_eq!(pane.selected_bytes, 0);
    pane.set_quick_filter(String::new());
    assert!(
        pane.selected_entries().is_empty(),
        "clearing the filter picks nothing either"
    );

    // A selected file that still matches stays selected.
    pane.selection.select_only(1);
    pane.set_quick_filter("ap".into());
    let names: Vec<_> = pane
        .selected_entries()
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, ["apricot"]);
}

#[test]
fn filtering_keeps_a_separately_focused_file_even_when_its_row_changes() {
    let mut pane = pane_listing(&["a.txt", "b.keep", "c.keep", "d.keep"], false);
    pane.view_mode = ViewMode::Columns;
    pane.selection.select_only(0);
    pane.selection.move_focus(2, 4);
    pane.set_quick_filter("keep".into());
    assert!(pane.selected_entries().is_empty());
    pane.selection.toggle_at_cursor();
    assert_eq!(pane.primary_selected_entry().unwrap().name, "c.keep");
}

/// In Columns view a filter that hides the selection must not auto-select a match:
/// Enter after typing `ap` would otherwise open the first match, not the file picked.
#[test]
fn columns_filter_hiding_the_selection_selects_no_match() {
    let mut pane = pane_listing(&["apple", "apricot", "banana", "cherry"], false);
    pane.view_mode = ViewMode::Columns;
    pane.rebuild_filter();
    assert_eq!(
        pane.selected_entries().len(),
        1,
        "initial Columns selection"
    );
    pane.selection.select_only(3); // cherry
    pane.set_quick_filter("ap".into());
    assert!(!pane.filtered_indices.is_empty(), "matches remain listed");
    assert!(
        pane.selected_entries().is_empty(),
        "no match is auto-selected"
    );
    assert_eq!(pane.selected_bytes, 0);
    // A refresh while still filtered must not reselect either.
    pane.set_entries(pane.entries.clone());
    assert!(
        pane.selected_entries().is_empty(),
        "refresh while filtered selects nothing"
    );
}

#[test]
fn the_filter_ignores_case_and_accents() {
    let mut pane = pane_listing(&["Zoo", "Étés", "été"], true);
    pane.quick_filter = "ÉTÉ".into();
    pane.rebuild_filter();
    assert_eq!(pane.filtered_indices.len(), 2);
    pane.quick_filter = "ete".into();
    pane.rebuild_filter();
    assert_eq!(pane.filtered_indices.len(), 2, "no accents typed");
}

#[test]
fn quick_filter_matches_do_not_leak_into_the_next_short_entry() {
    let files = ["Annual-REPORT.txt", "B", "C-rép", "D", "E-ReP", "FÖ"];
    let mut pane = pane_listing(&files, false);
    pane.set_quick_filter("REP".into());
    let names: Vec<_> = pane
        .filtered_indices
        .iter()
        .map(|&i| pane.entries[i].name.as_str())
        .collect();
    assert_eq!(names, ["Annual-REPORT.txt", "C-rép", "E-ReP"]);
}

/// User-approved 2026-12-11: a new or renamed item the view leaves out says why.
#[test]
fn an_unlisted_name_gives_the_reason() {
    let mut pane = pane_listing(&[], false);
    assert_eq!(pane.unlisted_reason(".notes"), Some("hidden files are off"));
    assert_eq!(pane.unlisted_reason("notes"), None);
    pane.quick_filter = "rep".into();
    assert_eq!(
        pane.unlisted_reason("notes"),
        Some("the filter leaves it out")
    );
    assert_eq!(pane.unlisted_reason("Report.txt"), None);
    pane.show_hidden = true;
    pane.quick_filter.clear();
    assert_eq!(pane.unlisted_reason(".notes"), None);
}

/// The unrelated result has the same basename as the renamed file and comes first.
#[test]
fn a_pending_location_selects_only_that_search_result_after_a_rename() {
    let intended = Location::local("/dir/one/bb-match.txt");
    let mut pane = PaneModel::new(
        Location::Search {
            query: "bb-match".into(),
            scope: SearchScope::Global,
        },
        ViewMode::Details,
        false,
    );
    let mut results = pane_listing(&["bb-match.txt", "bb-match.txt"], false).entries;
    results[0].location = Location::local("/dir/two/bb-match.txt");
    results[1].location = intended.clone();
    pane.pending_selection = [intended.clone()].into();
    pane.set_presorted_entries(results);
    assert_eq!(pane.selected_entries().len(), 1);
    assert_eq!(pane.selected_entries()[0].location, intended);
    assert_eq!(pane.selection.cursor, Some(1));
}

/// Undoing a rename in a search tab keeps the renamed file selected, not the other
/// folder's result with the same basename; redoing the rename follows it again.
#[test]
fn undo_then_redo_a_rename_in_a_search_tab_keeps_the_renamed_file_selected() {
    let renamed = Path::new("/dir/one/bb-match.txt");
    let original = Path::new("/dir/one/aa-match.txt");
    let listing = |path: &Path| {
        let name = path.file_name().unwrap().to_str().unwrap();
        let mut results = pane_listing(&[name, "bb-match.txt"], false).entries;
        results[0].location = Location::local(path);
        results[1].location = Location::local("/dir/two/bb-match.txt");
        results
    };
    let mut pane = PaneModel::new(
        Location::Search {
            query: "match.txt".into(),
            scope: SearchScope::Global,
        },
        ViewMode::Details,
        false,
    );
    pane.set_presorted_entries(listing(renamed));
    pane.selection.select_only(0);
    for (from, to) in [(renamed, original), (original, renamed)] {
        pane.follow_renames(&HashMap::from([(from, to)]));
        pane.set_presorted_entries(listing(to));
        assert_eq!(pane.selected_entries().len(), 1);
        assert_eq!(pane.selected_entries()[0].location, Location::local(to));
        assert_eq!(pane.selection.cursor, Some(0));
    }
}

#[test]
fn repeated_rows_for_one_selected_location_refresh_to_the_last_occurrence() {
    let mut pane = pane_listing(&["a.txt", "b.txt", "b.txt", "c.txt"], false);
    pane.selection.select_only(1);
    pane.selection.select_range(2, false);
    pane.set_presorted_entries(pane.entries.clone());
    assert_eq!(pane.selection.selected, BTreeSet::from([2]));
    assert_eq!(pane.selection.anchor, Some(2));
    assert_eq!(pane.selection.cursor, Some(2));
    assert_eq!(pane.selected_bytes, 1);
}

/// `iter_selected_entries` walks the selected visible positions ascending, so a
/// noncontiguous selection (inserted out of order) and duplicate paths repeat in
/// listing order, and the `Vec` API collects exactly that sequence.
#[test]
fn iter_selected_entries_yields_visible_order_after_quick_filter() {
    let mut pane = pane_listing(
        &[
            "a-match.txt",
            "b-skip.txt",
            "c-match.txt",
            "c-match.txt",
            "d-skip.txt",
            "e-match.txt",
        ],
        false,
    );
    // Noncontiguous positions {0, 2, 3, 5} over the full listing, toggled out of order;
    // the two `c-match.txt` rows share one path.
    pane.selection.select_only(5);
    pane.selection.toggle(0);
    pane.selection.toggle(3);
    pane.selection.toggle(2);
    let names: Vec<&str> = pane
        .iter_selected_entries()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["a-match.txt", "c-match.txt", "c-match.txt", "e-match.txt"]
    );
    let paths: Vec<&Path> = pane
        .iter_selected_entries()
        .filter_map(|entry| entry.location.as_local_path())
        .collect();
    assert_eq!(
        paths,
        [
            Path::new("/data/a-match.txt"),
            Path::new("/data/c-match.txt"),
            Path::new("/data/c-match.txt"),
            Path::new("/data/e-match.txt"),
        ]
    );
    let vec_names: Vec<&str> = pane
        .selected_entries()
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(vec_names, names);

    // Under the quick filter the visible rows are the four matches, whose entry
    // positions (0, 2, 3, 5) stay noncontiguous; selecting them again out of order
    // still iterates in that visible order, duplicates included.
    pane.set_quick_filter("match".into());
    pane.selection.clear();
    pane.selection.select_only(3);
    pane.selection.toggle(0);
    pane.selection.toggle(2);
    pane.selection.toggle(1);
    let names: Vec<&str> = pane
        .iter_selected_entries()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["a-match.txt", "c-match.txt", "c-match.txt", "e-match.txt"]
    );
    let vec_names: Vec<&str> = pane
        .selected_entries()
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(vec_names, names);
}

#[test]
fn one_selected_item_remaps_divergent_anchor_and_cursor() {
    let mut pane = pane_listing(&["a.txt", "a.txt", "b.txt", "b.txt", "c.txt"], false);
    pane.selection.select_only(2);
    pane.selection.anchor = Some(0);
    pane.set_presorted_entries(pane.entries.clone());
    assert_eq!(pane.selection.selected, BTreeSet::from([3]));
    assert_eq!(pane.selection.cursor, Some(3));
    assert_eq!(pane.selection.anchor, Some(1));
    assert_eq!(pane.selected_bytes, 1);
}
