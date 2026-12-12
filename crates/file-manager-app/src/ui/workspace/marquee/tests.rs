use file_manager_core::{EntryFlags, FileEntry, FileKind, Location, PaneModel, ViewMode};

use super::{marquee_initial_selection, select_marquee_hits};

fn file(name: &str, size: u64) -> FileEntry {
    FileEntry {
        name: name.into(),
        extension: String::new(),
        location: Location::local(format!("/dir/{name}")),
        size: Some(size),
        modified_secs: 0,
        created_secs: 0,
        flags: EntryFlags::empty(),
        kind: FileKind::Other,
        type_label: "File".into(),
        preview_stamp: Default::default(),
    }
}

fn assert_selected(pane: &PaneModel, names: &[&str], bytes: u64) {
    let selected: Vec<&str> = pane
        .selected_entries()
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(selected, names);
    assert_eq!(pane.selected_bytes, bytes);
}

#[test]
fn resizing_the_pane_keeps_down_and_marquee_on_the_same_grid_tile() {
    use super::super::layout::grid_columns;
    use super::{MarqueeRect, compute_marquee_hits};

    let mut pane = PaneModel::new(Location::local("/dir"), ViewMode::Grid, false);
    pane.set_entries((1..=14).map(|i| file(&format!("{i:02}.txt"), 1)).collect());
    pane.selection.select_only(0);
    // Seven 134 px tiles, six 8 px gaps and two 12 px margins fit exactly at 1010.
    for (width, second_row) in [(1015.0, 7), (1010.0, 7), (1009.0, 6), (894.0, 6)] {
        let cols = grid_columns(width, 116);
        let rect = MarqueeRect {
            left: 20.,
            right: 60.,
            top: 160.,
            bottom: 210.,
        };
        let hits = compute_marquee_hits(ViewMode::Grid, 14, cols, 144., width, (0., width), rect);
        assert_eq!(hits, [second_row]);
        assert_eq!(pane.grid_rows_from_cursor(1, cols), Some(second_row));
    }
}

#[test]
fn additive_marquee_tracks_locations_across_refresh_and_removal() {
    let mut pane = PaneModel::new(Location::local("/dir"), ViewMode::Columns, false);
    let mut entries = vec![
        file("banana", 20),
        file("carrot", 30),
        file("date", 40),
        file("fig", 50),
        file("grape", 60),
    ];
    pane.set_entries(entries.clone());
    pane.selection.select_only(1);
    pane.recompute_selection_bytes();
    let initial = marquee_initial_selection(&mut pane, true);
    select_marquee_hits(&mut pane, ViewMode::Columns, vec![3, 4], &initial);
    assert_selected(&pane, &["carrot", "fig", "grape"], 140);

    entries.push(file("apple", 10));
    pane.set_entries(entries.clone());
    select_marquee_hits(&mut pane, ViewMode::Columns, vec![5], &initial);
    assert_selected(&pane, &["carrot", "grape"], 90);

    entries.retain(|file| file.name != "carrot");
    pane.set_entries(entries);
    select_marquee_hits(&mut pane, ViewMode::Columns, vec![], &initial);
    assert_selected(&pane, &[], 0);
}
