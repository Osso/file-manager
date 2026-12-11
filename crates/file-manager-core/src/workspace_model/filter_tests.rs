//! Type-ahead and the quick filter.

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
fn type_ahead_and_filter_ignore_case_and_accents() {
    let mut pane = pane_listing(&["Zoo", "Étés", "été"], true);
    let hit = pane.find_type_ahead("éT").unwrap();
    assert!(
        pane.visible_entry(hit)
            .unwrap()
            .name
            .to_lowercase()
            .starts_with("ét")
    );
    let hit = pane.find_type_ahead("et").unwrap();
    assert_ne!(pane.visible_entry(hit).unwrap().name, "Zoo");
    pane.quick_filter = "ÉTÉ".into();
    pane.rebuild_filter();
    assert_eq!(pane.filtered_indices.len(), 2);
    pane.quick_filter = "ete".into();
    pane.rebuild_filter();
    assert_eq!(pane.filtered_indices.len(), 2, "no accents typed");
}

#[test]
fn a_longer_type_ahead_prefix_keeps_the_item_that_still_matches() {
    let mut pane = pane_listing(&["apple", "apricot", "avocado"], false);
    pane.selection.select_only(0);
    // A first letter moves on to the next match; each further letter stays while it matches.
    let hit = pane.find_type_ahead("a").unwrap();
    assert_eq!(hit, 1);
    pane.selection.select_only(hit);
    assert_eq!(pane.find_type_ahead("ap"), Some(1));
    assert_eq!(pane.find_type_ahead("app"), Some(0));
}

#[test]
fn repeating_one_type_ahead_letter_cycles_through_the_names_starting_with_it() {
    let mut pane = pane_listing(&["apple", "banana", "apricot", "avocado"], false);
    let name = |pane: &PaneModel, idx: usize| pane.visible_entry(idx).unwrap().name.clone();
    pane.selection.select_only(0);
    let mut visited = Vec::new();
    for typed in ["a", "aa", "aA", "aaaa"] {
        let hit = pane.find_type_ahead(typed).unwrap();
        visited.push(name(&pane, hit));
        pane.selection.select_only(hit);
    }
    assert_eq!(visited, ["apricot", "avocado", "apple", "apricot"]);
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
