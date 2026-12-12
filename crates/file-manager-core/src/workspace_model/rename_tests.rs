//! Selection across a completed rename: `follow_renames` carries it before the reload.

use super::*;
use std::path::Path as FsPath;

/// A 1-byte file in /data with the given name; its location is that path.
fn file(name: &str) -> FileEntry {
    FileEntry {
        name: name.into(),
        extension: String::new(),
        location: Location::local(format!("/data/{name}")),
        size: Some(1),
        modified_secs: 0,
        created_secs: 0,
        flags: crate::entry::EntryFlags::empty(),
        kind: crate::entry::FileKind::Other,
        type_label: "File".into(),
    }
}

/// A pane at /data listing `names`.
fn pane_listing(names: &[&str]) -> PaneModel {
    let mut pane = PaneModel::new(Location::local("/data"), ViewMode::Details, false);
    pane.set_entries(names.iter().map(|name| file(name)).collect());
    pane
}

fn selected_locations(pane: &PaneModel) -> Vec<Location> {
    pane.selected_entries()
        .iter()
        .map(|entry| entry.location.clone())
        .collect()
}

fn renames(pairs: &[(&str, &str)]) -> HashMap<&FsPath, &FsPath> {
    pairs
        .iter()
        .map(|(old, new)| (FsPath::new(old) as &FsPath, FsPath::new(new) as &FsPath))
        .collect()
}

/// A bulk swap exchanges the two names: the selected file keeps its contents, so it stays
/// selected at the other name while the unselected file does not become selected.
#[test]
fn a_bulk_swap_keeps_the_selection_on_the_same_contents() {
    let mut pane = pane_listing(&["a.txt", "b.txt", "keep.txt"]);
    pane.selection.select_only(0); // a.txt
    pane.follow_renames(&renames(&[
        ("/data/a.txt", "/data/b.txt"),
        ("/data/b.txt", "/data/a.txt"),
    ]));
    pane.set_entries(
        ["a.txt", "b.txt", "keep.txt"]
            .iter()
            .map(|name| file(name))
            .collect(),
    );
    assert_eq!(
        selected_locations(&pane),
        [Location::local("/data/b.txt")],
        "the file that held a.txt now holds b.txt"
    );
    assert_eq!(pane.selection.cursor, Some(1));

    // Selecting both swapped files keeps both selected.
    pane.selection.toggle(0);
    pane.follow_renames(&renames(&[
        ("/data/b.txt", "/data/a.txt"),
        ("/data/a.txt", "/data/b.txt"),
    ]));
    pane.set_entries(
        ["a.txt", "b.txt", "keep.txt"]
            .iter()
            .map(|name| file(name))
            .collect(),
    );
    assert_eq!(
        selected_locations(&pane),
        [
            Location::local("/data/a.txt"),
            Location::local("/data/b.txt")
        ],
        "both files keep their selection"
    );
}

/// An undo then a redo before any reload maps the outstanding selection each time, so the
/// selection never ends up on the stale rows underneath.
#[test]
fn undo_then_redo_before_a_reload_maps_the_pending_selection() {
    let mut pane = pane_listing(&["x.txt", "y.txt"]);
    pane.selection.select_only(0); // x.txt, shown in the stale rows
    pane.pending_selection = HashSet::from([Location::local("/data/z.txt")]);

    pane.follow_renames(&renames(&[("/data/z.txt", "/data/w.txt")])); // undo
    assert_eq!(
        pane.pending_selection,
        HashSet::from([Location::local("/data/w.txt")]),
        "undo maps the pending selection"
    );

    pane.follow_renames(&renames(&[("/data/w.txt", "/data/z.txt")])); // redo
    assert_eq!(
        pane.pending_selection,
        HashSet::from([Location::local("/data/z.txt")]),
        "redo maps the pending selection again"
    );

    pane.set_entries(
        ["x.txt", "y.txt", "z.txt"]
            .iter()
            .map(|name| file(name))
            .collect(),
    );
    assert_eq!(
        selected_locations(&pane),
        [Location::local("/data/z.txt")],
        "the pending file is selected, not the stale row"
    );
    assert_eq!(pane.selection.cursor, Some(2));
    assert!(pane.pending_selection.is_empty(), "consumed by the listing");
}
