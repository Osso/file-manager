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
