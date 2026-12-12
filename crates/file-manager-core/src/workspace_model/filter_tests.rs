//! The quick filter.

use super::*;
use crate::entry::EntryFlags;

/// A pane at /data listing `names`, each a folder or (with `folders` false) a 1-byte file.
fn pane_listing(names: &[&str], folders: bool) -> PaneModel {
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
            })
            .collect(),
    );
    pane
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
