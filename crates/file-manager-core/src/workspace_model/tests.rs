use std::time::{SystemTime, UNIX_EPOCH};

use super::*;
use crate::entry::FileKind;

#[test]
fn focus_moves_leave_the_selection_and_ctrl_space_toggles_the_cursor_item() {
    let mut sel = SelectionSet::default();
    sel.select_only(1);
    assert_eq!(sel.move_focus(2, 5), Some(3));
    assert_eq!(sel.toggle_at_cursor(), Some(3));
    assert_eq!(sel.move_focus(1, 5), Some(4));
    assert_eq!(sel.move_focus(1, 5), Some(4), "stops at the last item");
    assert_eq!(sel.selected, BTreeSet::from([1, 3]));
    assert_eq!(sel.toggle_at_cursor(), Some(4));
    assert_eq!(sel.move_focus(-3, 5), Some(1));
    assert_eq!(sel.toggle_at_cursor(), Some(1));
    assert_eq!(sel.selected, BTreeSet::from([3, 4]));
    // Shift after a focus move extends from the focused item.
    sel.move_cursor(1, 5, true);
    assert_eq!(sel.selected, BTreeSet::from([1, 2]));

    let mut empty = SelectionSet::default();
    assert_eq!(empty.toggle_at_cursor(), None);
    assert_eq!(empty.move_focus(1, 0), None);
    assert_eq!(
        empty.move_focus(-1, 3),
        Some(2),
        "no cursor: Up starts at the end"
    );
    assert!(empty.selected.is_empty());
}

fn file(name: &str) -> FileEntry {
    FileEntry {
        name: name.into(),
        extension: String::new(),
        location: Location::local(format!("/tmp/sel/{name}")),
        kind: FileKind::Other,
        size: Some(1),
        modified_secs: 0,
        created_secs: 0,
        type_label: "File".into(),
        flags: crate::entry::EntryFlags::empty(),
    }
}

fn selected_names(pane: &PaneModel) -> Vec<&str> {
    pane.selected_entries()
        .iter()
        .map(|e| e.name.as_str())
        .collect()
}

#[test]
fn the_selection_stays_on_its_file_when_the_list_around_it_changes() {
    let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Details, false);
    pane.show_hidden = true;
    pane.set_entries(["b", ".hidden", "c", "d"].map(file).to_vec());
    pane.selection.select_only(2); // .hidden, b, [c], d
    assert_eq!(selected_names(&pane), ["c"]);

    pane.show_hidden = false;
    pane.rebuild_filter();
    assert_eq!(selected_names(&pane), ["c"], "hiding a file above it");

    pane.set_entries(["a", "b", "c", "d"].map(file).to_vec());
    assert_eq!(
        selected_names(&pane),
        ["c"],
        "a reload adds a file above it"
    );
    assert_eq!(pane.primary_selected_entry().unwrap().name, "c");

    pane.set_entries(["a", "b", "d"].map(file).to_vec());
    assert_eq!(
        selected_names(&pane),
        ["d"],
        "once it is gone, the item now in its place is selected"
    );

    // The cursor can rest on an item that is not selected (Ctrl-click twice).
    pane.selection.select_only(0);
    pane.selection.toggle(1);
    pane.selection.toggle(1);
    assert_eq!(selected_names(&pane), ["a"]);
    pane.set_entries(["b", "d"].map(file).to_vec());
    assert_eq!(
        selected_names(&pane),
        ["b"],
        "a vanished selection is replaced by the item below it"
    );
}

/// User decision 2026-12-11: deleting a selected block selects the item just below it, whichever
/// way the block was selected; a block at the end leaves the new last item selected.
#[test]
fn a_deleted_block_selects_the_item_below_it_whichever_way_it_was_selected() {
    let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Details, false);
    for (anchor, cursor) in [(1, 2), (2, 1)] {
        pane.set_entries(["a", "b", "c", "d", "e"].map(file).to_vec());
        pane.selection.select_only(anchor);
        pane.selection.select_range(cursor, false);
        pane.set_entries(["a", "d", "e"].map(file).to_vec());
        assert_eq!(selected_names(&pane), ["d"], "cursor on item {cursor}");
    }
    pane.set_entries(["a", "b", "c"].map(file).to_vec());
    pane.selection.select_only(2);
    pane.selection.select_range(1, false);
    pane.set_entries(["a"].map(file).to_vec());
    assert_eq!(selected_names(&pane), ["a"]);
}

#[test]
fn an_unlisted_item_to_select_leaves_nothing_selected() {
    let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Details, false);
    pane.set_entries(["a", "b", "c"].map(file).to_vec());
    pane.selection.select_only(1);

    // `b` renamed to `.b` with hidden files off.
    pane.pending_selection = [file(".b").location].into();
    let mut hidden = file(".b");
    hidden.flags.insert(crate::entry::EntryFlags::IS_HIDDEN);
    pane.set_entries(vec![file("a"), hidden, file("c")]);
    assert!(selected_names(&pane).is_empty());
    assert_eq!(pane.selection.cursor, None);
    assert_eq!(pane.selected_bytes, 0);

    // The quick filter leaves a new item out.
    pane.selection.select_only(0);
    pane.quick_filter = "c".into();
    pane.rebuild_filter();
    pane.pending_selection = [file("new").location].into();
    pane.set_entries(["a", "c", "new"].map(file).to_vec());
    assert!(selected_names(&pane).is_empty());

    // A listed one is selected.
    pane.pending_selection = [file("c").location].into();
    pane.set_entries(["a", "c", "new"].map(file).to_vec());
    assert_eq!(selected_names(&pane), ["c"]);
}

#[test]
fn several_names_to_select_are_all_selected_with_the_cursor_on_the_first_listed() {
    let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Details, false);
    pane.set_entries(["b1", "b2", "c"].map(file).to_vec());
    pane.selection.select_only(0);
    pane.selection.select_range(1, true);

    // b1, b2 renamed to z2, z1: they sort after c.
    pane.pending_selection = [file("z2").location, file("z1").location].into();
    pane.set_entries(["z2", "c", "z1"].map(file).to_vec());
    assert_eq!(selected_names(&pane), ["z1", "z2"]);
    assert_eq!(pane.selection.cursor, Some(1));
    assert_eq!(pane.selection.anchor, Some(1));
    assert_eq!(pane.selected_bytes, 2);
}

#[test]
fn a_gone_cursor_file_moves_the_cursor_to_the_nearest_selected_file() {
    let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Details, false);
    pane.set_entries(["a", "b", "c", "d", "e", "f"].map(file).to_vec());
    // Shift+Up from e to b: anchor e, cursor b.
    pane.selection.select_only(4);
    pane.selection.select_range(1, false);
    pane.set_entries(["a", "c", "d", "e", "f"].map(file).to_vec());

    assert_eq!(selected_names(&pane), ["c", "d", "e"]);
    let cursor = pane.selection.cursor.and_then(|i| pane.visible_entry(i));
    assert_eq!(
        cursor.map(|e| e.name.as_str()),
        Some("c"),
        "not the last, e"
    );
    let anchor = pane.selection.anchor.and_then(|i| pane.visible_entry(i));
    assert_eq!(anchor.map(|e| e.name.as_str()), Some("e"));
}

#[test]
fn a_gone_cursor_file_prefers_the_nearer_selected_file_above() {
    let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Details, false);
    pane.set_entries(
        ["a", "b", "c", "d", "e", "f", "g", "h", "i"]
            .map(file)
            .to_vec(),
    );
    // Selected d and i, then Ctrl-click e: the cursor rests on e.
    pane.selection.select_only(3);
    pane.selection.toggle(8);
    pane.selection.toggle(4);
    pane.set_entries(["a", "b", "c", "d", "f", "g", "h", "i"].map(file).to_vec());
    let cursor = pane.selection.cursor.and_then(|i| pane.visible_entry(i));
    assert_eq!(
        cursor.map(|e| e.name.as_str()),
        Some("d"),
        "not i, further below"
    );
}

#[test]
fn columns_select_the_first_entry_again_after_a_filter_that_matched_nothing() {
    let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Columns, false);
    pane.set_entries(["a", "b"].map(file).to_vec());
    pane.quick_filter = "zz".into();
    pane.rebuild_filter();
    assert!(pane.selection.is_empty());
    pane.quick_filter.clear();
    pane.rebuild_filter();
    assert_eq!(selected_names(&pane), ["a"]);
}

/// `loading` means the entries are not the location's yet: set by each change of location,
/// cleared by its listing, so a reload of the same folder leaves the shown entries usable.
#[test]
fn a_pane_loads_only_until_its_location_is_listed() {
    let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Columns, false);
    assert!(pane.loading, "a new pane has no listing yet");
    pane.set_entries(["a", "b"].map(file).to_vec());
    assert!(!pane.loading);
    assert!(pane.navigate_to(Location::local("/tmp/other")));
    assert!(pane.loading, "the entries shown are the previous folder's");
    pane.set_entries(["c"].map(file).to_vec());
    assert!(pane.go_back().is_some());
    assert!(pane.loading, "Back");
    pane.set_entries(["a", "b"].map(file).to_vec());
    assert!(pane.go_forward().is_some());
    assert!(pane.loading, "Forward");
}

/// A folder picker pane selects nothing on its own: not the first entry in Columns, not the
/// folder left by Up or Back (user decision 2026-12-11), so confirming returns the folder shown.
#[test]
fn a_pane_that_does_not_preselect_leaves_the_selection_to_the_user() {
    let mut pane = PaneModel::new(Location::local("/tmp/sel/beta"), ViewMode::Columns, false);
    pane.preselects = false;
    assert_eq!(pane.go_up(), Some(Location::local("/tmp/sel")));
    pane.set_entries(["alpha", "beta"].map(file).to_vec());
    assert!(
        pane.selection.is_empty(),
        "Up does not select the folder left"
    );
    pane.quick_filter = "zz".into();
    pane.rebuild_filter();
    pane.quick_filter.clear();
    pane.rebuild_filter();
    assert!(
        pane.selection.is_empty(),
        "Columns does not select the first entry"
    );
    assert!(pane.navigate_to(Location::local("/tmp/sel/beta")));
    assert_eq!(pane.go_back(), Some(Location::local("/tmp/sel")));
    assert!(pane.pending_selection.is_empty(), "Back does not either");
}

#[test]
fn grid_rows_keep_the_column_and_skip_group_headers() {
    let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Grid, false);
    let mut entries = ["a", "b", "c", "d", "e"].map(file).to_vec();
    entries.push(FileEntry {
        kind: FileKind::Folder,
        ..file("dir")
    });
    pane.set_entries(entries);
    pane.set_group_by(GroupBy::Type);
    // Folders: [dir] / Files: [a b c] [d e]
    let name = |pane: &PaneModel, i: Option<usize>| {
        i.and_then(|i| pane.visible_entry(i))
            .map(|e| e.name.clone())
    };
    assert_eq!(
        name(&pane, pane.grid_rows_from_cursor(1, 3)),
        Some("dir".into()),
        "no cursor"
    );
    pane.selection.select_only(pane.filtered_indices.len() - 1); // e
    assert_eq!(
        name(&pane, pane.grid_rows_from_cursor(-1, 3)),
        Some("b".into())
    );
    assert_eq!(
        name(&pane, pane.grid_rows_from_cursor(-2, 3)),
        Some("dir".into()),
        "shorter row"
    );
    assert_eq!(
        name(&pane, pane.grid_rows_from_cursor(15, 3)),
        Some("e".into()),
        "clamped"
    );
}

#[test]
fn date_groups_follow_local_calendar_days() {
    let modified = |secs: i64| FileEntry {
        name: "f".into(),
        extension: String::new(),
        location: Location::local("/tmp/f"),
        kind: FileKind::Other,
        size: Some(1),
        modified_secs: secs,
        created_secs: 0,
        type_label: "File".into(),
        flags: crate::entry::EntryFlags::empty(),
    };
    let now = jiff::civil::date(2026, 12, 9)
        .at(12, 0, 0, 0)
        .in_tz("America/Chicago")
        .unwrap();
    let label = |secs| entry_group_bucket(&modified(secs), GroupBy::DateModified, &now).1;
    // 2026-12-09 00:30 CST: minutes into today.
    assert_eq!(label(1_796_797_800), "Today");
    // 2026-12-08 23:30 CST: one hour earlier, but yesterday (a rolling 24 h window said Today).
    assert_eq!(label(1_796_794_200), "Yesterday");
    // 2026-12-03 12:00 CST: six calendar days back.
    assert_eq!(label(1_796_320_800), "This Week");
    // 2026-12-02 12:00 CST: seven calendar days back.
    assert_eq!(label(1_796_234_400), "This Month");
}

#[test]
fn selection_set_handles_single_toggle_range_and_arrows() {
    let mut sel = SelectionSet::default();
    sel.select_only(1);
    assert_eq!(sel.len(), 1);
    assert!(sel.contains(1));

    sel.select_range(4, false);
    assert_eq!(
        sel.selected.iter().copied().collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );

    sel.toggle(2);
    assert!(!sel.contains(2));
    assert_eq!(sel.len(), 3);

    sel.move_cursor(1, 5, false);
    assert_eq!(sel.selected.iter().copied().collect::<Vec<_>>(), vec![3]);

    // Ctrl+Shift+Down from index 3 selects 3..=7 (anchor stays at 3).
    assert_eq!(sel.select_to_boundary(true, 8, true), Some(7));
    assert_eq!(
        sel.selected.iter().copied().collect::<Vec<_>>(),
        vec![3, 4, 5, 6, 7]
    );
    assert_eq!(sel.anchor, Some(3));
    assert_eq!(sel.cursor, Some(7));

    // Flipping immediately to Ctrl+Shift+Up selects 0..=3 around the same anchor.
    assert_eq!(sel.select_to_boundary(false, 8, true), Some(0));
    assert_eq!(
        sel.selected.iter().copied().collect::<Vec<_>>(),
        vec![0, 1, 2, 3]
    );
    assert_eq!(sel.anchor, Some(3));
    assert_eq!(sel.cursor, Some(0));
}

/// Leaving a folder deleted outside the app is not kept in the history: Back goes to the
/// folder before it, not to the deleted one.
#[test]
fn leaving_a_deleted_folder_does_not_add_it_to_back() {
    let mut pane = PaneModel::new(Location::local("/data"), ViewMode::Details, false);
    pane.navigate_to(Location::local("/data/x/y"));
    assert!(pane.leave_deleted_folder(Location::local("/data/x")));
    assert_eq!(pane.location, Location::local("/data/x"));
    assert_eq!(pane.go_back(), Some(Location::local("/data")));
    assert!(!pane.can_go_back());

    // Opened from its parent: Back does not lead to the parent it is already in.
    let mut pane = PaneModel::new(Location::local("/data"), ViewMode::Details, false);
    pane.navigate_to(Location::local("/data/x"));
    pane.navigate_to(Location::local("/data/x/y"));
    pane.leave_deleted_folder(Location::local("/data/x"));
    assert_eq!(pane.go_back(), Some(Location::local("/data")));
}

#[test]
fn pane_history_works() {
    let mut tab = TabModel::new(Location::Trash, ViewMode::Details, false);

    assert!(tab.pane.navigate_to(Location::local("/data/Projects")));
    assert!(tab.pane.can_go_back());
    assert_eq!(tab.pane.go_back(), Some(Location::Trash));
    assert!(tab.pane.can_go_forward());
    assert_eq!(
        tab.pane.go_forward(),
        Some(Location::local("/data/Projects"))
    );
}

#[test]
fn columns_navigation_restores_child_and_moves_cursor() {
    use crate::entry::EntryFlags;
    let parent = std::env::temp_dir().join("columns-navigation");
    let child = parent.join("beta");
    let mut pane = PaneModel::new(Location::local(&child), ViewMode::Columns, false);
    assert_eq!(pane.go_up(), Some(Location::local(&parent)));
    let entries = ["alpha", "beta", "gamma"].map(|name| FileEntry {
        name: name.into(),
        extension: String::new(),
        location: Location::local(parent.join(name)),
        size: None,
        modified_secs: 0,
        created_secs: 0,
        flags: EntryFlags::IS_DIR,
        kind: FileKind::Folder,
        type_label: "Folder".into(),
    });
    pane.set_entries(entries.to_vec());
    assert_eq!(
        pane.primary_selected_entry().unwrap().location,
        Location::local(&child)
    );
    assert_eq!(pane.selection.move_cursor(15, 3, false), Some(2));
    assert_eq!(pane.selection.move_cursor(-15, 3, true), Some(0));
    assert_eq!(pane.selection.len(), 3);
    assert!(pane.navigate_to(Location::local(&child)));
    pane.set_entries(vec![FileEntry {
        name: "readme.txt".into(),
        location: Location::local(child.join("readme.txt")),
        flags: EntryFlags::empty(),
        kind: FileKind::Document,
        ..entries[0].clone()
    }]);
    assert_eq!(pane.primary_selected_entry().unwrap().name, "readme.txt");
}

#[cfg(target_os = "linux")]
#[test]
fn clear_listing_drops_details_rows_and_selection() {
    let dir = std::env::temp_dir().join("clear-listing");
    let mut pane = PaneModel::new(Location::local(&dir), ViewMode::Details, false);
    pane.set_presorted_entries(vec![FileEntry {
        name: "a.txt".into(),
        extension: "txt".into(),
        location: Location::local(dir.join("a.txt")),
        size: Some(5),
        modified_secs: 0,
        created_secs: 0,
        flags: crate::entry::EntryFlags::empty(),
        kind: FileKind::Document,
        type_label: "Text".into(),
    }]);
    pane.selection.select_only(0);
    pane.recompute_selection_bytes();
    assert!(!pane.details_rows.is_empty());

    pane.clear_listing(Some("Permission denied".into()));

    assert!(pane.details_rows.is_empty());
    assert!(pane.filtered_indices.is_empty());
    assert!(pane.primary_selected_entry().is_none());
    assert_eq!(pane.selected_bytes, 0);
    assert_eq!(pane.error.as_deref(), Some("Permission denied"));
}

#[test]
fn go_up_selects_the_exact_case_child_in_every_view() {
    let parent = std::env::temp_dir().join("columns-navigation");
    for mode in [
        ViewMode::Columns,
        ViewMode::Details,
        ViewMode::Compact,
        ViewMode::Grid,
    ] {
        let mut pane = PaneModel::new(Location::local(parent.join("beta")), mode, false);
        assert_eq!(pane.go_up(), Some(Location::local(&parent)));
        pane.set_presorted_entries(folders(&Location::local(&parent), &["Beta", "beta"]));
        assert_eq!(
            pane.primary_selected_entry().unwrap().name,
            "beta",
            "{mode:?}"
        );
    }
}

#[test]
fn up_and_back_select_only_the_folder_left_when_labels_are_identical() {
    use std::os::unix::ffi::OsStrExt;
    let parent = Location::local("/data");
    let mut entries = folders(&parent, &["dir-�", "dir-�"]);
    let raw_paths = [b"/data/dir-\x80", b"/data/dir-\x81"];
    for (entry, raw) in entries.iter_mut().zip(raw_paths) {
        entry.location = Location::local(std::ffi::OsStr::from_bytes(raw));
    }
    let child = entries[1].location.clone();
    let mut pane = PaneModel::new(parent.clone(), ViewMode::Columns, false);
    for navigate in [PaneModel::go_up, PaneModel::go_back] {
        assert!(pane.navigate_to(child.clone()));
        assert_eq!(navigate(&mut pane), Some(parent.clone()));
        pane.set_presorted_entries(entries.clone());
        assert_eq!(pane.selected_entries(), [&entries[1]]);
        assert_eq!(pane.primary_selected_entry(), Some(&entries[1]));
    }
}

#[test]
fn up_and_back_inside_an_archive_select_only_the_folder_left_when_labels_are_identical() {
    use std::os::unix::ffi::OsStrExt;
    let bytes = |raw: &[u8]| std::ffi::OsString::from_bytes(raw.to_vec());
    let parent = Location::Archive {
        archive_path: "/data/pack.tar".into(),
        inner_path: std::path::PathBuf::new(),
    };
    let mut entries = folders(&parent, &["dir-�", "dir-�"]);
    let raw_parts = [b"dir-\x80", b"dir-\x81"];
    for (entry, raw) in entries.iter_mut().zip(raw_parts) {
        entry.location = Location::archive("/data/pack.tar", bytes(raw));
    }
    assert_ne!(entries[0].location, entries[1].location);
    let child = entries[1].location.clone();
    let mut pane = PaneModel::new(parent.clone(), ViewMode::Columns, false);
    for navigate in [PaneModel::go_up, PaneModel::go_back] {
        assert!(pane.navigate_to(child.clone()));
        assert_eq!(navigate(&mut pane), Some(parent.clone()));
        pane.set_presorted_entries(entries.clone());
        assert_eq!(pane.selected_entries(), [&entries[1]]);
        assert_eq!(pane.primary_selected_entry(), Some(&entries[1]));
    }
}

fn folders(parent: &Location, names: &[&str]) -> Vec<FileEntry> {
    names
        .iter()
        .map(|name| FileEntry {
            location: match parent {
                Location::Local(path) => Location::local(path.join(name)),
                Location::Archive {
                    archive_path,
                    inner_path,
                } => Location::archive(archive_path.clone(), inner_path.join(name)),
                _ => panic!("unexpected parent: {parent:?}"),
            },
            size: None,
            flags: crate::entry::EntryFlags::IS_DIR,
            kind: FileKind::Folder,
            type_label: "Folder".into(),
            ..file(name)
        })
        .collect()
}

#[test]
fn go_up_inside_an_archive_selects_where_it_came_from() {
    let archive = |inner: &str| Location::Archive {
        archive_path: "/data/pack.zip".into(),
        inner_path: inner.into(),
    };
    let mut pane = PaneModel::new(archive("docs/img"), ViewMode::Details, false);
    assert_eq!(pane.go_up(), Some(archive("docs")));
    pane.set_presorted_entries(folders(&archive("docs"), &["css", "img"]));
    assert_eq!(pane.primary_selected_entry().unwrap().name, "img");

    // From the archive root, Up selects the archive file in its folder.
    let mut pane = PaneModel::new(archive(""), ViewMode::Details, false);
    let data = Location::local("/data");
    assert_eq!(pane.go_up(), Some(data.clone()));
    pane.set_presorted_entries(folders(&data, &["other.zip", "pack.zip"]));
    assert_eq!(pane.primary_selected_entry().unwrap().name, "pack.zip");
}

#[test]
fn a_name_to_select_does_not_outlive_its_folder() {
    let parent = Location::local("/data/parent");
    // Up sets a name; the load fails, then a later folder lists the same name.
    let mut pane = PaneModel::new(
        Location::local("/data/parent/beta"),
        ViewMode::Details,
        false,
    );
    pane.go_up();
    pane.clear_listing(Some("Permission denied".into()));
    pane.set_presorted_entries(folders(&parent, &["alpha", "beta"]));
    assert!(pane.primary_selected_entry().is_none());

    // Up, then on to another folder before the listing arrives.
    let mut pane = PaneModel::new(
        Location::local("/data/parent/beta"),
        ViewMode::Details,
        false,
    );
    pane.go_up();
    pane.navigate_to(Location::local("/data/other"));
    pane.set_presorted_entries(folders(&Location::local("/data/other"), &["beta"]));
    assert!(pane.primary_selected_entry().is_none());

    // Back to the parent sets "beta"; Forward into beta before that listing arrives.
    let beta = Location::local("/data/parent/beta");
    let mut pane = PaneModel::new(parent.clone(), ViewMode::Details, false);
    pane.navigate_to(beta.clone());
    pane.go_back();
    pane.go_forward();
    pane.set_presorted_entries(folders(&beta, &["beta"]));
    assert!(pane.primary_selected_entry().is_none());
}

#[test]
fn handles_100k_entries_sort_filter_and_select_all_fast() {
    use crate::entry::{EntryFlags, FileKind, SortColumn};

    let mut pane = PaneModel::new(Location::local("/data/BigDir"), ViewMode::Details, true);
    let entries: Vec<FileEntry> = (0..100_000usize)
        .map(|i| FileEntry {
            name: format!("asset_{:06}.png", 99_999 - i),
            extension: "png".to_string(),
            location: Location::Local(std::path::PathBuf::from(format!(
                "/data/BigDir/asset_{:06}.png",
                99_999 - i
            ))),
            size: Some((i as u64 + 1) * 64),
            modified_secs: 1_700_000_000 + i as i64,
            created_secs: 1_700_000_000 + i as i64,
            flags: EntryFlags::empty(),
            kind: FileKind::Image,
            type_label: "PNG Image".to_string(),
        })
        .collect();

    pane.set_entries(entries);
    assert_eq!(pane.filtered_indices.len(), 100_000);
    assert_eq!(pane.visible_entry(0).unwrap().name, "asset_000000.png");

    pane.selection.select_all(pane.filtered_indices.len());
    pane.recompute_selection_bytes();
    assert_eq!(pane.selection.len(), 100_000);
    assert!(pane.selected_bytes > 0);

    // Resort by Type and Size while all 100k items are selected (must stay O(N log N), not O(N^2)).
    pane.sort.toggle_column(SortColumn::Type);
    pane.resort();
    assert_eq!(pane.selection.len(), 100_000);

    pane.sort.toggle_column(SortColumn::Size);
    pane.resort();
    assert_eq!(pane.visible_entry(0).unwrap().name, "asset_000000.png");

    // Quick filter over 100k names.
    pane.quick_filter = "054321".to_string();
    pane.rebuild_filter();
    assert_eq!(pane.filtered_indices.len(), 1);
}

#[test]
fn groups_entries_by_type_and_date_modified_preserving_order() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let mut pane = PaneModel::new(Location::local("/tmp"), ViewMode::Details, true);
    pane.set_entries(vec![
        FileEntry {
            name: "old.rs".into(),
            extension: "rs".into(),
            location: Location::local("/tmp/old.rs"),
            kind: FileKind::Code,
            size: Some(100),
            modified_secs: now - 400 * 86_400,
            created_secs: 0,
            type_label: "Rust Source".into(),
            flags: crate::entry::EntryFlags::empty(),
        },
        FileEntry {
            name: "photo.png".into(),
            extension: "png".into(),
            location: Location::local("/tmp/photo.png"),
            kind: FileKind::Image,
            size: Some(500),
            modified_secs: now - 120,
            created_secs: 0,
            type_label: "PNG Image".into(),
            flags: crate::entry::EntryFlags::empty(),
        },
        FileEntry {
            name: "docs".into(),
            extension: String::new(),
            location: Location::local("/tmp/docs"),
            kind: FileKind::Folder,
            size: None,
            modified_secs: now - 3 * 86_400,
            created_secs: 0,
            type_label: "File Folder".into(),
            flags: crate::entry::EntryFlags::IS_DIR,
        },
    ]);

    pane.set_group_by(GroupBy::Type);
    assert_eq!(
        pane.details_rows,
        vec![
            DetailsDisplayRow::GroupHeader {
                label: "Folders",
                count: 1
            },
            DetailsDisplayRow::Entry(0),
            DetailsDisplayRow::GroupHeader {
                label: "Images",
                count: 1
            },
            DetailsDisplayRow::Entry(1),
            DetailsDisplayRow::GroupHeader {
                label: "Code",
                count: 1
            },
            DetailsDisplayRow::Entry(2),
        ]
    );
    assert_eq!(pane.visible_entry(0).unwrap().name, "docs");
    assert_eq!(pane.visible_entry(1).unwrap().name, "photo.png");
    assert_eq!(pane.visible_entry(2).unwrap().name, "old.rs");

    // Rows of `old.rs` (entry 2) count the three group headers above it.
    assert_eq!(pane.list_row_of(ViewMode::Details, 2, 4), 5);
    assert_eq!(pane.list_row_of(ViewMode::Grid, 2, 4), 5);
    assert_eq!(pane.list_row_of(ViewMode::Compact, 2, 4), 5);
    assert_eq!(pane.list_row_of(ViewMode::Columns, 2, 4), 2);

    pane.set_group_by(GroupBy::DateModified);
    assert_eq!(pane.visible_entry(0).unwrap().name, "photo.png");
    assert_eq!(pane.visible_entry(1).unwrap().name, "docs");
    assert_eq!(pane.visible_entry(2).unwrap().name, "old.rs");
    assert!(matches!(
        pane.details_rows[0],
        DetailsDisplayRow::GroupHeader {
            label: "Today",
            count: 1
        }
    ));

    // Columns shows no groups: the name sort, no header rows.
    pane.view_mode = ViewMode::Columns;
    pane.rebuild_filter();
    assert_eq!(pane.visible_entry(0).unwrap().name, "docs");
    assert_eq!(pane.visible_entry(1).unwrap().name, "old.rs");
    assert!(
        pane.details_rows
            .iter()
            .all(|row| matches!(row, DetailsDisplayRow::Entry(_)))
    );
}

/// A click on the old folder's rows while the new one loads (they stay drawn) does not
/// select the new folder's item at that row once it is listed.
#[test]
fn a_click_during_a_folder_load_does_not_select_in_the_new_folder() {
    let files = |dir: &str, names: &[&str]| -> Vec<FileEntry> {
        names
            .iter()
            .map(|name| FileEntry {
                name: (*name).into(),
                extension: String::new(),
                location: Location::local(format!("{dir}/{name}")),
                size: None,
                modified_secs: 0,
                created_secs: 0,
                flags: crate::entry::EntryFlags::IS_DIR,
                kind: FileKind::Folder,
                type_label: "Folder".into(),
            })
            .collect()
    };
    let mut pane = PaneModel::new(Location::local("/old"), ViewMode::Details, false);
    pane.set_presorted_entries(files("/old", &["o1", "o2", "o3"]));
    assert!(pane.navigate_to(Location::local("/new")));
    pane.selection.select_only(1);

    pane.set_presorted_entries(files("/new", &["n1", "n2", "n3"]));

    assert!(pane.selection.is_empty(), "{:?}", pane.selection.selected);
    // A refresh of a listed folder still keeps its selection.
    pane.selection.select_only(2);
    pane.set_presorted_entries(files("/new", &["n1", "n2", "n3"]));
    assert_eq!(pane.primary_selected_entry().unwrap().name, "n3");
}
