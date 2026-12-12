//! Status-bar selection total: a selected folder with pending or partial size
//! makes the total a lower bound ("≥"); a complete total stays exact.

use file_manager_core::{EntryFlags, FileEntry, FileKind, Location, PaneModel, SizeUnit, ViewMode};

use super::pane_summary;

fn entry(name: &str, size: Option<u64>, flags: EntryFlags, kind: FileKind) -> FileEntry {
    FileEntry {
        name: name.into(),
        extension: String::new(),
        location: Location::local(format!("/dir/{name}")),
        size,
        modified_secs: 0,
        created_secs: 0,
        flags,
        kind,
        type_label: if kind == FileKind::Folder {
            "Folder"
        } else {
            "File"
        }
        .into(),
        preview_stamp: Default::default(),
    }
}

fn pane_with_both_selected() -> PaneModel {
    let mut pane = PaneModel::new(Location::local("/dir"), ViewMode::Details, false);
    pane.set_presorted_entries(vec![
        entry("folder", None, EntryFlags::IS_DIR, FileKind::Folder),
        entry("file.txt", Some(200), EntryFlags::empty(), FileKind::Other),
    ]);
    pane.selection.select_all(pane.filtered_indices.len());
    pane.recompute_selection_bytes();
    pane
}

fn set_folder_size(pane: &mut PaneModel, size: u64, partial: bool) {
    let folder = &mut pane.entries[0];
    folder.size = Some(size);
    folder.flags.set(EntryFlags::SIZE_PARTIAL, partial);
    pane.recompute_selection_bytes();
}

#[test]
fn pending_and_partial_folder_sizes_make_the_selected_total_a_lower_bound() {
    let mut pane = pane_with_both_selected();
    assert_eq!(
        pane_summary(&pane, SizeUnit::Binary).as_str(),
        "2 items  •  2 selected (≥ 200 B)"
    );

    set_folder_size(&mut pane, 300, true);
    assert_eq!(
        pane_summary(&pane, SizeUnit::Binary).as_str(),
        "2 items  •  2 selected (≥ 500 B)"
    );

    set_folder_size(&mut pane, 400, false);
    assert_eq!(
        pane_summary(&pane, SizeUnit::Binary).as_str(),
        "2 items  •  2 selected (600 B)"
    );
}

#[test]
fn an_unselected_incomplete_folder_does_not_lower_bound_a_file_only_total() {
    let mut pane = pane_with_both_selected();
    set_folder_size(&mut pane, 300, true);
    pane.selection.select_only(1);
    pane.recompute_selection_bytes();

    assert_eq!(
        pane_summary(&pane, SizeUnit::Binary).as_str(),
        "2 items  •  1 selected (200 B)"
    );
}
