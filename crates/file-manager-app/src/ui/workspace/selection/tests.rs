use file_manager_core::{EntryFlags, FileEntry, FileKind, Location, PaneModel, ViewMode};

use super::{collapse_to_pressed_item, move_pane_focus};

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

fn selected_pane() -> PaneModel {
    let mut pane = PaneModel::new(Location::local("/dir"), ViewMode::Details, false);
    pane.set_entries(vec![file("beta", 20), file("delta", 40), file("gamma", 60)]);
    pane.selection.select_all(pane.filtered_indices.len());
    pane.recompute_selection_bytes();
    pane
}

fn assert_selection(pane: &PaneModel, names: &[&str], bytes: u64, cursor: usize) {
    let selected: Vec<&str> = pane
        .selected_entries()
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(selected, names);
    assert_eq!(pane.selected_bytes, bytes);
    assert_eq!(pane.selection.cursor, Some(cursor));
}

#[test]
fn focus_moves_the_preview_and_shift_anchor_without_changing_selected_files() {
    let mut pane = selected_pane();
    let names = ["beta", "delta", "gamma"];
    assert!(!move_pane_focus(&mut pane, "left", 2));
    assert_selection(&pane, &names, 120, 2);
    assert!(move_pane_focus(&mut pane, "up", 2));
    assert_selection(&pane, &names, 120, 1);
    assert_eq!(pane.primary_selected_entry().unwrap().name, "delta");
    pane.view_mode = ViewMode::Grid;
    pane.set_group_by(file_manager_core::GroupBy::Type);
    assert!(move_pane_focus(&mut pane, "down", 2));
    assert_selection(&pane, &names, 120, 2);
    assert!(move_pane_focus(&mut pane, "up", 2));
    assert_selection(&pane, &names, 120, 0);
    assert!(move_pane_focus(&mut pane, "right", 2));
    assert_selection(&pane, &names, 120, 1);
    pane.selection.move_cursor(1, 3, true);
    pane.recompute_selection_bytes();
    assert_selection(&pane, &["delta", "gamma"], 100, 2);
}

#[test]
fn release_selects_the_pressed_item_after_its_row_moves() {
    let mut pane = selected_pane();
    let pressed = pane.visible_entry(1).unwrap().location.clone();
    pane.set_entries(vec![
        file("alpha", 10),
        file("beta", 20),
        file("delta", 40),
        file("gamma", 60),
    ]);
    assert!(collapse_to_pressed_item(&mut pane, &pressed));
    assert_selection(&pane, &["delta"], 40, 2);
}

#[test]
fn release_keeps_the_surviving_selection_when_the_pressed_item_is_gone() {
    let mut pane = selected_pane();
    let pressed = pane.visible_entry(1).unwrap().location.clone();
    pane.set_entries(vec![file("alpha", 10), file("beta", 20), file("gamma", 60)]);
    assert!(!collapse_to_pressed_item(&mut pane, &pressed));
    assert_selection(&pane, &["beta", "gamma"], 80, 2);
}
