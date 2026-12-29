use super::*;

fn private_trash(test: &str) -> Option<PathBuf> {
    crate::private_trash(module_path!(), test)
}

#[test]
fn undo_restores_what_delete_moved_to_trash_and_redo_trashes_it_again() {
    let Some(root) =
        private_trash("undo_restores_what_delete_moved_to_trash_and_redo_trashes_it_again")
    else {
        return;
    };
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (a, b) = (work.join("a.txt"), work.join("b.txt"));
    // An older a.txt in the Trash, from a delete before this one: undo leaves it there.
    std::fs::write(&a, "old").unwrap();
    move_to_trash(std::slice::from_ref(&a)).unwrap();

    std::fs::write(&a, "new").unwrap();
    std::fs::write(&b, "b").unwrap();
    let (undo, result) = trash_with_undo(&[a.clone(), b.clone()]);
    result.unwrap();
    assert!(!a.exists() && !b.exists());
    let mut history = UndoHistory::default();
    history.push(undo.unwrap());

    let mut restored_paths = Vec::new();
    assert_eq!(
        history
            .undo_with_restored(|path| restored_paths.push(path.to_path_buf()))
            .unwrap(),
        "Undid Move 2 items to Trash"
    );
    restored_paths.sort();
    assert_eq!(restored_paths, [a.clone(), b.clone()]);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "new");
    assert!(b.exists());
    let in_trash = || file_manager_platform::list_trash_items().unwrap().len();
    assert_eq!(in_trash(), 1, "the older a.txt stays in the Trash");

    history.redo().unwrap();
    assert!(!a.exists() && !b.exists());
    assert_eq!(in_trash(), 3);
    history.undo().unwrap();
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "new");
    assert_eq!(in_trash(), 1);

    // Redo with an item gone moves nothing, so nothing is trashed without an undo.
    std::fs::remove_file(&b).unwrap();
    let err = history.redo().unwrap_err();
    assert!(err.contains("no longer exists"), "{err}");
    assert!(a.exists());
    assert_eq!(in_trash(), 1);

    // Undoing made links trashes the links, not what they point to.
    let (soft, hard) = (work.join("a - symlink.txt"), work.join("a - hardlink.txt"));
    std::os::unix::fs::symlink(&a, &soft).unwrap();
    std::fs::hard_link(&a, &hard).unwrap();
    history.push(UndoAction::CreateLinks {
        created: vec![soft.clone(), hard.clone()],
    });
    restored_paths.clear();
    assert_eq!(
        history
            .undo_with_restored(|path| restored_paths.push(path.to_path_buf()))
            .unwrap(),
        "Undid Create 2 links"
    );
    assert!(restored_paths.is_empty());
    assert!(soft.symlink_metadata().is_err() && !hard.exists());
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "new");
    assert_eq!(in_trash(), 3);

    // A redo that trashes only some items keeps an undo entry for those it moved.
    use std::os::unix::fs::PermissionsExt;
    let locked = work.join("locked");
    std::fs::create_dir(&locked).unwrap();
    let c = locked.join("c.txt");
    let files = root.join("data/Trash/files");
    let before = names_in(&files);
    std::fs::write(&c, "c").unwrap();
    let (undo, result) = trash_with_undo(&[a.clone(), c.clone()]);
    result.unwrap();
    history.push(undo.unwrap());
    history.undo().unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    // Root can move out of a read-only folder; the case does not exist then.
    let blocked = std::fs::write(locked.join("probe"), "").is_err();
    let (changed, redo) = history.redo_with_action();
    let changed = changed.map(UndoAction::label);
    let undo_after = history.undo();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    if blocked {
        assert_eq!(changed.as_deref(), Some("Move \"a.txt\" to Trash"));
        let err = redo.unwrap_err();
        assert!(err.contains("Moved 1 of 2"), "{err}");
        assert_eq!(undo_after.unwrap(), "Undid Move \"a.txt\" to Trash");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "c");
        assert_eq!(names_in(&files), before, "failed redo left a placeholder");
    }
}

fn delete_pair(root: &Path) -> (UndoHistory, PathBuf, PathBuf) {
    let (a, b) = (root.join("a.txt"), root.join("b.txt"));
    std::fs::write(&a, b"original").unwrap();
    std::fs::write(&b, b"survivor").unwrap();
    let (undo, result) = trash_with_undo(&[a.clone(), b.clone()]);
    result.unwrap();
    let mut history = UndoHistory::default();
    history.push(undo.unwrap());
    (history, a, b)
}

/// A later date makes the old newest-by-path rule fail regardless of directory order.
fn add_later_version(root: &Path, path: &Path) -> PathBuf {
    let trash = root.join("data/Trash");
    let data = trash.join("files/later.txt");
    std::fs::write(&data, b"later").unwrap();
    let info = format!(
        "[Trash Info]\nPath={}\nDeletionDate=2099-01-01T01:02:03\n",
        path.display()
    );
    std::fs::write(trash.join("info/later.txt.trashinfo"), info).unwrap();
    data
}

fn only_entry_for(path: &Path) -> file_manager_platform::TrashEntry {
    let items = file_manager_platform::list_trash_items().unwrap();
    let mut matches = items
        .into_iter()
        .filter(|entry| entry.original_path == path);
    let entry = matches.next().unwrap();
    assert!(matches.next().is_none());
    entry
}

#[test]
fn undo_ignores_a_later_version_of_the_same_path() {
    let Some(root) = private_trash("undo_ignores_a_later_version_of_the_same_path") else {
        return;
    };
    let (mut history, a, b) = delete_pair(&root);
    let other = add_later_version(&root, &a);
    history.undo().unwrap();
    assert_eq!(std::fs::read(&a).unwrap(), b"original");
    assert_eq!(std::fs::read(&b).unwrap(), b"survivor");
    assert_eq!(std::fs::read(&other).unwrap(), b"later");
    history.redo().unwrap();
    assert!(!a.exists() && !b.exists());
    history.undo().unwrap();
    assert_eq!(std::fs::read(&a).unwrap(), b"original");
    assert_eq!(std::fs::read(other).unwrap(), b"later");
}

#[test]
fn undo_reports_a_purged_delete_and_restores_the_other_items() {
    let Some(root) = private_trash("undo_reports_a_purged_delete_and_restores_the_other_items")
    else {
        return;
    };
    let (mut history, a, b) = delete_pair(&root);
    let original = only_entry_for(&a);
    let other = add_later_version(&root, &a);
    file_manager_platform::purge_trash_items(&[original]).unwrap();
    let mut restored_paths = Vec::new();
    let err = history
        .undo_with_restored(|path| restored_paths.push(path.to_path_buf()))
        .unwrap_err();
    assert!(
        err.contains("Restored 1 of 2 items. No longer in the Trash:"),
        "{err}"
    );
    assert!(err.contains("a.txt"), "{err}");
    assert!(
        err.ends_with("Removed from the undo list: Move 2 items to Trash."),
        "{err}"
    );
    assert_eq!(restored_paths, std::slice::from_ref(&b));
    assert!(!a.exists());
    assert_eq!(std::fs::read(b).unwrap(), b"survivor");
    assert_eq!(std::fs::read(other).unwrap(), b"later");
    assert_eq!(history.undo().unwrap_err(), "Nothing to undo.");
}

#[test]
fn undo_skips_an_entry_that_reused_the_purged_id() {
    let Some(root) = private_trash("undo_skips_an_entry_that_reused_the_purged_id") else {
        return;
    };
    let (mut history, a, b) = delete_pair(&root);
    let original = only_entry_for(&a);
    file_manager_platform::purge_trash_items(std::slice::from_ref(&original)).unwrap();
    std::fs::write(&a, b"replacement").unwrap();
    move_to_trash(std::slice::from_ref(&a)).unwrap();
    assert_eq!(only_entry_for(&a).id, original.id);
    // A Trash view that still shows the purged item must not delete its successor.
    let stale =
        file_manager_platform::purge_trash_items(std::slice::from_ref(&original)).unwrap_err();
    assert!(stale.contains("no longer in the Trash"), "{stale}");
    let err = history.undo().unwrap_err();
    assert!(
        err.contains("No longer in the Trash:") && err.contains("a.txt"),
        "{err}"
    );
    assert!(!a.exists());
    assert_eq!(std::fs::read(b).unwrap(), b"survivor");
    assert_eq!(only_entry_for(&a).id, original.id);
    let data = root
        .join("data/Trash/files")
        .join(Path::new(&original.id).file_stem().unwrap());
    assert_eq!(std::fs::read(data).unwrap(), b"replacement");
}

fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fm-two-phase-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_move_undo_across_drives_brings_links_back_as_links() {
    let here = scratch_dir("undo-xdev");
    let there =
        std::path::Path::new("/dev/shm").join(format!("fm-undo-xdev-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&there);
    std::fs::create_dir_all(there.join("dir")).unwrap();
    std::fs::write(there.join("dir/f"), "F").unwrap();
    std::os::unix::fs::symlink("f", there.join("dir/link")).unwrap();
    std::os::unix::fs::symlink("nowhere", there.join("dangling")).unwrap();
    let mut history = UndoHistory::default();
    history.push(UndoAction::Move {
        pairs: vec![
            (here.join("dir"), there.join("dir")),
            (here.join("dangling"), there.join("dangling")),
        ],
        replaced: Vec::new(),
        merged_folders: Vec::new(),
    });
    let result = history.undo();
    let gone = !there.join("dir").exists() && there.join("dangling").symlink_metadata().is_err();
    std::fs::remove_dir_all(&there).unwrap();
    result.unwrap();
    assert!(gone);
    assert_eq!(
        std::fs::read_link(here.join("dir/link")).unwrap(),
        Path::new("f")
    );
    assert_eq!(
        std::fs::read_link(here.join("dangling")).unwrap(),
        Path::new("nowhere")
    );
    assert_eq!(std::fs::read_to_string(here.join("dir/f")).unwrap(), "F");
}

#[test]
fn a_move_undo_that_fails_part_way_puts_back_what_it_moved() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = scratch_dir("undo-rollback");
    std::fs::create_dir_all(dir.join("locked")).unwrap();
    std::fs::create_dir_all(dir.join("to")).unwrap();
    std::fs::write(dir.join("to/a"), "A").unwrap();
    std::fs::write(dir.join("to/b"), "B").unwrap();
    // Undo moves the last pair first: b goes back, then a cannot enter the locked folder.
    let pairs = vec![
        (dir.join("locked/a"), dir.join("to/a")),
        (dir.join("b"), dir.join("to/b")),
    ];
    std::fs::set_permissions(dir.join("locked"), std::fs::Permissions::from_mode(0o500)).unwrap();
    let mut history = UndoHistory::default();
    history.push(UndoAction::Move {
        pairs,
        replaced: Vec::new(),
        merged_folders: Vec::new(),
    });
    let result = history.undo();
    std::fs::set_permissions(dir.join("locked"), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(result.is_err());
    assert_eq!(names_in(&dir.join("to")), ["a", "b"]);
    assert!(!dir.join("b").exists());
}

#[test]
fn rename_undo_and_redo_handle_a_link_that_points_nowhere() {
    let dir = scratch_dir("dangling");
    std::os::unix::fs::symlink("missing-target", dir.join("b")).unwrap();
    let mut history = UndoHistory::default();
    history.push(UndoAction::Rename {
        from: dir.join("a"),
        to: dir.join("b"),
    });
    history.undo().unwrap();
    assert_eq!(names_in(&dir), ["a"]);
    history.redo().unwrap();
    assert_eq!(names_in(&dir), ["b"]);
    // A dangling link in the way is still in the way.
    std::os::unix::fs::symlink("missing-target", dir.join("a")).unwrap();
    assert!(history.undo().is_err());
    assert_eq!(names_in(&dir), ["a", "b"]);
}

#[test]
fn undoing_a_creation_refuses_what_replaced_or_removed_it() {
    let dir = std::env::temp_dir().join(format!("fm-undo-create-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("elsewhere")).unwrap();

    // A created folder replaced by a link to a folder: the link stays.
    let folder = dir.join("made");
    std::os::unix::fs::symlink(dir.join("elsewhere"), &folder).unwrap();
    let err = UndoAction::CreateDir {
        path: folder.clone(),
    }
    .execute_undo(|_| {})
    .unwrap_err();
    let link_kept = folder.symlink_metadata().unwrap().file_type().is_symlink();

    // A created file that is gone: an error, not "undone".
    let file = dir.join("gone.txt");
    let gone = UndoAction::CreateFile { path: file }.execute_undo(|_| {});

    // An empty created folder is removed.
    let empty = dir.join("empty");
    std::fs::create_dir(&empty).unwrap();
    let undone = UndoAction::CreateDir {
        path: empty.clone(),
    }
    .execute_undo(|_| {});
    let empty_removed = !empty.exists();

    std::fs::remove_dir_all(&dir).unwrap();
    assert!(err.contains("no longer the folder"), "{err}");
    assert!(link_kept);
    assert!(gone.unwrap_err().contains("no longer exists"));
    assert!(undone.is_ok());
    assert!(empty_removed);
}

#[test]
fn two_phase_rename_swaps_names() {
    let dir = scratch_dir("swap");
    std::fs::write(dir.join("a"), "A").unwrap();
    std::fs::write(dir.join("b"), "B").unwrap();
    let pairs = [
        (dir.join("a"), dir.join("b")),
        (dir.join("b"), dir.join("a")),
    ];
    rename_pairs_two_phase(&pairs).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("a")).unwrap(), "B");
    assert_eq!(std::fs::read_to_string(dir.join("b")).unwrap(), "A");
    assert_eq!(names_in(&dir), ["a", "b"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn bulk_undo_and_redo_rename_nothing_when_an_item_is_gone_or_a_name_is_taken() {
    let dir = scratch_dir("bulk-undo");
    std::fs::write(dir.join("a"), "A").unwrap();
    std::fs::write(dir.join("b"), "B").unwrap();
    let pairs = vec![
        (dir.join("a"), dir.join("x")),
        (dir.join("b"), dir.join("y")),
    ];
    rename_pairs_two_phase(&pairs).unwrap();
    let mut history = UndoHistory::default();
    history.push(UndoAction::BulkRename {
        pairs: pairs.clone(),
    });

    // A new "a" was made after the rename: undo must not replace it.
    std::fs::write(dir.join("a"), "new A").unwrap();
    let err = history.undo().unwrap_err();
    assert!(err.contains("already exists"), "{err}");
    assert_eq!(names_in(&dir), ["a", "x", "y"]);
    assert_eq!(std::fs::read_to_string(dir.join("a")).unwrap(), "new A");
    // The failed entry was dropped.
    assert_eq!(history.undo().unwrap_err(), "Nothing to undo.");

    // "x" is gone: undo must not restore only "y".
    std::fs::remove_file(dir.join("a")).unwrap();
    std::fs::remove_file(dir.join("x")).unwrap();
    history.push(UndoAction::BulkRename { pairs });
    let err = history.undo().unwrap_err();
    assert!(err.contains("no longer exists"), "{err}");
    assert_eq!(names_in(&dir), ["y"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn redo_of_a_move_with_an_item_gone_moves_nothing() {
    let dir = scratch_dir("redo-partial");
    std::fs::create_dir_all(dir.join("to")).unwrap();
    std::fs::write(dir.join("a"), "A").unwrap();
    std::fs::write(dir.join("b"), "B").unwrap();
    let pairs = vec![
        (dir.join("a"), dir.join("to/a")),
        (dir.join("b"), dir.join("to/b")),
    ];
    let mut history = UndoHistory::default();
    history.push(UndoAction::Move {
        pairs: pairs.clone(),
        replaced: Vec::new(),
        merged_folders: Vec::new(),
    });
    // Undo with the moved items not where the move put them: nothing to move back.
    let err = history.undo().unwrap_err();
    assert!(err.contains("no longer exists"), "{err}");
    assert!(
        err.ends_with("Removed from the undo list: Move 2 items."),
        "{err}"
    );
    assert_eq!(names_in(&dir), ["a", "b", "to"]);
    std::fs::rename(dir.join("a"), dir.join("to/a")).unwrap();
    std::fs::rename(dir.join("b"), dir.join("to/b")).unwrap();
    history.push(UndoAction::Move {
        pairs,
        replaced: Vec::new(),
        merged_folders: Vec::new(),
    });

    history.undo().unwrap();
    std::fs::remove_file(dir.join("a")).unwrap();
    let err = history.redo().unwrap_err();
    assert!(err.contains("no longer exists"), "{err}");
    assert!(
        err.ends_with("Removed from the redo list: Move 2 items."),
        "{err}"
    );
    assert_eq!(history.redo().unwrap_err(), "Nothing to redo.");
    assert_eq!(names_in(&dir), ["b", "to"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A hard link to the source is an item of its own (unlike a case variant on vfat), so it
/// is a taken name: nothing is renamed and both names stay.
#[test]
fn two_phase_rename_refuses_a_target_that_is_a_hard_link_to_the_source() {
    let dir = scratch_dir("hardlink");
    std::fs::write(dir.join("a"), "A").unwrap();
    std::fs::hard_link(dir.join("a"), dir.join("b")).unwrap();
    let err = rename_pairs_two_phase(&[(dir.join("a"), dir.join("b"))]).unwrap_err();
    assert!(err.contains("already exists"), "{err}");
    assert_eq!(names_in(&dir), ["a", "b"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_phase_rename_failure_restores_every_source() {
    let dir = scratch_dir("rollback");
    std::fs::write(dir.join("a"), "A").unwrap();
    std::fs::write(dir.join("b"), "B").unwrap();
    // The first pair completes; the second cannot (its target folder is missing).
    let pairs = [
        (dir.join("a"), dir.join("x")),
        (dir.join("b"), dir.join("missing").join("y")),
    ];
    let err = rename_pairs_two_phase(&pairs).unwrap_err();
    assert!(err.starts_with("Failed to rename to"), "{err}");
    assert!(!err.contains("could not restore"), "{err}");
    assert_eq!(names_in(&dir), ["a", "b"]);
    assert_eq!(std::fs::read_to_string(dir.join("a")).unwrap(), "A");
    assert_eq!(std::fs::read_to_string(dir.join("b")).unwrap(), "B");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_phase_rename_failure_after_swap_restores_every_source() {
    let dir = scratch_dir("rollback-swap");
    std::fs::write(dir.join("a"), "alpha-a").unwrap();
    std::fs::write(dir.join("b"), "beta-b").unwrap();
    std::fs::write(dir.join("c"), "gamma-c").unwrap();
    // The swap completes; the third placement cannot (its target folder is missing).
    let pairs = [
        (dir.join("a"), dir.join("b")),
        (dir.join("b"), dir.join("a")),
        (dir.join("c"), dir.join("missing").join("y")),
    ];
    let err = rename_pairs_two_phase(&pairs).unwrap_err();
    assert!(err.starts_with("Failed to rename to"), "{err}");
    assert!(!err.contains("could not restore"), "{err}");
    assert_eq!(names_in(&dir), ["a", "b", "c"]);
    assert_eq!(std::fs::read_to_string(dir.join("a")).unwrap(), "alpha-a");
    assert_eq!(std::fs::read_to_string(dir.join("b")).unwrap(), "beta-b");
    assert_eq!(std::fs::read_to_string(dir.join("c")).unwrap(), "gamma-c");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_second_spelling_of_a_bulk_target_cannot_overwrite_the_first_file() {
    let dir = scratch_dir("same-target");
    let alias = dir.join("alias");
    std::os::unix::fs::symlink(&dir, &alias).unwrap();
    std::fs::write(dir.join("a"), b"first").unwrap();
    std::fs::write(dir.join("b"), b"second").unwrap();
    let pairs = [
        (dir.join("a"), dir.join("new")),
        (dir.join("b"), alias.join("new")),
    ];
    assert!(rename_pairs_two_phase(&pairs).is_err());
    assert_eq!(std::fs::read(dir.join("a")).unwrap(), b"first");
    assert_eq!(std::fs::read(dir.join("b")).unwrap(), b"second");
    assert_eq!(names_in(&dir), ["a", "alias", "b"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn undo_and_redo_rename_and_move_round_trip() {
    let root = std::env::temp_dir().join(format!("file_manager_undo_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir_a = root.join("A");
    let dir_b = root.join("B");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();

    let f1 = dir_a.join("old.txt");
    let f2 = dir_a.join("new.txt");
    std::fs::write(&f1, b"hello").unwrap();
    std::fs::rename(&f1, &f2).unwrap();

    let mut hist = UndoHistory::default();
    hist.push(UndoAction::Rename {
        from: f1.clone(),
        to: f2.clone(),
    });

    hist.undo().unwrap();
    assert!(f1.exists() && !f2.exists());

    hist.redo().unwrap();
    assert!(f2.exists() && !f1.exists());

    let moved = dir_b.join("new.txt");
    std::fs::rename(&f2, &moved).unwrap();
    hist.push(UndoAction::Move {
        pairs: vec![(f2.clone(), moved.clone())],
        replaced: Vec::new(),
        merged_folders: Vec::new(),
    });
    hist.undo().unwrap();
    assert!(f2.exists() && !moved.exists());
    hist.redo().unwrap();
    assert!(moved.exists() && !f2.exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn undo_and_redo_group_into_folder_round_trip() {
    let root = std::env::temp_dir().join(format!(
        "file_manager_undo_group_test_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let f1 = root.join("a.txt");
    let f2 = root.join("b.txt");
    std::fs::write(&f1, b"1").unwrap();
    std::fs::write(&f2, b"2").unwrap();

    let grouped_dir = root.join("Grouped");
    std::fs::create_dir(&grouped_dir).unwrap();
    let d1 = grouped_dir.join("a.txt");
    let d2 = grouped_dir.join("b.txt");
    std::fs::rename(&f1, &d1).unwrap();
    std::fs::rename(&f2, &d2).unwrap();

    let mut hist = UndoHistory::default();
    hist.push(UndoAction::GroupIntoFolder {
        folder: grouped_dir.clone(),
        pairs: vec![(f1.clone(), d1.clone()), (f2.clone(), d2.clone())],
    });

    hist.undo().unwrap();
    assert!(f1.exists() && f2.exists());
    assert!(!grouped_dir.exists());

    hist.redo().unwrap();
    assert!(grouped_dir.is_dir() && d1.exists() && d2.exists());
    assert!(!f1.exists() && !f2.exists());

    let _ = std::fs::remove_dir_all(&root);
}

/// A file someone writes to during the copy back must not be deleted with that writing.
#[test]
fn a_move_undo_across_drives_keeps_a_file_that_changes_during_the_copy() {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicBool, Ordering};
    let home = scratch_dir("xdev-busy");
    let far = Path::new("/dev/shm").join(format!("fm-undo-busy-{}", std::process::id()));
    std::fs::create_dir_all(far.join("dir")).unwrap();
    let busy = far.join("dir/log");
    std::fs::write(&busy, vec![b'x'; 64 << 20]).unwrap();
    let mut history = UndoHistory::default();
    history.push(UndoAction::Move {
        pairs: vec![(home.join("dir"), far.join("dir"))],
        replaced: Vec::new(),
        merged_folders: Vec::new(),
    });
    let done = AtomicBool::new(false);
    let mut log = std::fs::File::options().append(true).open(&busy).unwrap();
    let (result, added) = std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let mut added = 0;
            while !done.load(Ordering::Relaxed) {
                log.write_all(b"y").unwrap();
                added += 1;
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
            added
        });
        let result = history.undo();
        done.store(true, Ordering::Relaxed);
        (result, writer.join().unwrap())
    });
    let kept = std::fs::metadata(&busy).map(|m| m.len());
    let copy_left = home.join("dir").exists();
    std::fs::remove_dir_all(&far).unwrap();
    std::fs::remove_dir_all(&home).unwrap();
    assert!(result.unwrap_err().contains("changed while"));
    assert_eq!(kept.unwrap(), (64 << 20) + added);
    assert!(!copy_left);
}
