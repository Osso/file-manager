//! Keep selection on the same files through rename history.

use super::filter_tests::pane_listing;
use super::*;

#[test]
fn a_bulk_swap_changes_only_the_selected_name_in_the_swap() {
    let (a, b) = (Path::new("/data/a.txt"), Path::new("/data/b.txt"));
    let swap = HashMap::from([(a, b), (b, a)]);
    let mut pane = pane_listing(&["a.txt", "b.txt", "keep.txt"], false);
    pane.selection.select_only(0);
    pane.selection.toggle(2);
    pane.follow_renames(&swap);
    pane.set_entries(pane.entries.clone());
    assert_eq!(
        pane.selected_entries(),
        [&pane.entries[1], &pane.entries[2]]
    );
    assert_eq!(
        pane.primary_selected_entry().unwrap().location,
        Location::local(b)
    );

    pane.selection.toggle(0);
    pane.follow_renames(&swap);
    pane.set_entries(pane.entries.clone());
    assert_eq!(pane.selected_entries().len(), 3);
}

#[test]
fn a_deferred_tab_follows_undo_and_redo_before_its_listing_arrives() {
    let old = Path::new("/data/old.txt");
    let new = Path::new("/data/new.txt");
    let mut pane = pane_listing(&["a.txt", "new.txt"], false);
    pane.selection.select_only(0);
    pane.pending_selection = [Location::local(new)].into();
    pane.follow_renames(&HashMap::from([(new, old)]));
    let mut after_undo = pane.clone();
    after_undo.set_entries(pane_listing(&["a.txt", "old.txt"], false).entries);
    assert_eq!(after_undo.selected_entries(), [&after_undo.entries[1]]);

    pane.follow_renames(&HashMap::from([(old, new)]));
    pane.set_entries(pane.entries.clone());
    assert_eq!(pane.selected_entries(), [&pane.entries[1]]);
}
