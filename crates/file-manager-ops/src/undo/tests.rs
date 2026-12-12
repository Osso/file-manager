use super::*;

/// Runs in a child process whose `XDG_DATA_HOME` is a scratch folder, so the test Trash is
/// not the user's.
#[test]
fn undo_restores_what_delete_moved_to_trash_and_redo_trashes_it_again() {
    let Some(root) = std::env::var_os("FM_TRASH_UNDO_ROOT").map(PathBuf::from) else {
        let root = scratch_dir("trash-undo");
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "undo::tests::undo_restores_what_delete_moved_to_trash_and_redo_trashes_it_again",
                "--nocapture",
            ])
            .env("FM_TRASH_UNDO_ROOT", &root)
            .env("XDG_DATA_HOME", root.join("data"))
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let log = String::from_utf8_lossy(&out.stdout);
        // A wrong test name runs nothing and still exits 0.
        assert!(
            out.status.success() && log.contains("test result: ok. 1 passed"),
            "{log}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    };
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (a, b) = (work.join("a.txt"), work.join("b.txt"));
    // An older a.txt in the Trash, from a delete before this one: undo leaves it there.
    std::fs::write(&a, "old").unwrap();
    move_to_trash(std::slice::from_ref(&a)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));

    std::fs::write(&a, "new").unwrap();
    std::fs::write(&b, "b").unwrap();
    let (undo, result) = trash_with_undo(&[a.clone(), b.clone()]);
    result.unwrap();
    assert!(!a.exists() && !b.exists());
    let mut history = UndoHistory::default();
    history.push(undo.unwrap());

    assert_eq!(history.undo().unwrap(), "Undid Move 2 items to Trash");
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
    assert_eq!(history.undo().unwrap(), "Undid Create 2 links");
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
    let redo = history.redo();
    let undo_after = history.undo();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    if blocked {
        let err = redo.unwrap_err();
        assert!(err.contains("Moved 1 of 2"), "{err}");
        assert_eq!(undo_after.unwrap(), "Undid Move \"a.txt\" to Trash");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "c");
        assert_eq!(names_in(&files), before, "failed redo left a placeholder");
    }
}

/// Runs `test_name` again in a child process whose `XDG_DATA_HOME` is a scratch folder, so
/// the test Trash is not the user's. `root_var` carries the scratch root into the child.
fn spawn_in_isolated_trash(test_name: &str, root_var: &str, root: &Path) {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test_name, "--nocapture"])
        .env(root_var, root)
        .env("XDG_DATA_HOME", root.join("data"))
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(root);
    let log = String::from_utf8_lossy(&out.stdout);
    // A wrong test name runs nothing and still exits 0.
    assert!(
        out.status.success() && log.contains("test result: ok. 1 passed"),
        "{log}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The Trash id recorded in `action` for the item trashed from `path`.
fn trash_id_for(path: &Path, action: &UndoAction) -> std::ffi::OsString {
    match action {
        UndoAction::Trash { items } => items
            .iter()
            .find(|item| item.path.file_name() == path.file_name())
            .unwrap()
            .trash_id
            .clone(),
        other => panic!("expected a Trash undo action, got {other:?}"),
    }
}

fn trash_entry_by_id(id: &std::ffi::OsString) -> Option<file_manager_platform::TrashEntry> {
    file_manager_platform::list_trash_items()
        .unwrap()
        .into_iter()
        .find(|entry| &entry.id == id)
}

fn bytes_of_trash_entry(id: &std::ffi::OsString) -> Vec<u8> {
    let info = Path::new(id);
    let data = info
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("files")
        .join(info.file_stem().unwrap());
    std::fs::read(data).unwrap()
}

#[test]
fn undo_restores_the_deleted_version_not_a_later_same_path_trash_entry() {
    let Some(root) = std::env::var_os("FM_TRASH_UNDO_LATER_ROOT").map(PathBuf::from) else {
        let root = scratch_dir("trash-undo-later");
        spawn_in_isolated_trash(
            "undo::tests::undo_restores_the_deleted_version_not_a_later_same_path_trash_entry",
            "FM_TRASH_UNDO_LATER_ROOT",
            &root,
        );
        return;
    };
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (a, b) = (work.join("a.txt"), work.join("b.txt"));
    std::fs::write(&a, "deleted-version").unwrap();
    std::fs::write(&b, "b-version").unwrap();
    let (undo, result) = trash_with_undo(&[a.clone(), b.clone()]);
    result.unwrap();
    let undo = undo.unwrap();
    let deleted_id = trash_id_for(&a, &undo);
    assert_eq!(
        bytes_of_trash_entry(&deleted_id),
        b"deleted-version".to_vec()
    );

    // A later Delete of the same path. Its entry can share the deletion second (no sleep
    // needed), but it is not the entry this undo recorded.
    std::fs::write(&a, "later-version").unwrap();
    let (later, result) = trash_with_undo(std::slice::from_ref(&a));
    result.unwrap();
    let later_id = trash_id_for(&a, &later.unwrap());
    assert_ne!(later_id, deleted_id);
    assert_eq!(bytes_of_trash_entry(&later_id), b"later-version".to_vec());

    let mut history = UndoHistory::default();
    history.push(undo);
    assert_eq!(history.undo().unwrap(), "Undid Move 2 items to Trash");
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "deleted-version");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "b-version");
    assert!(
        trash_entry_by_id(&later_id).is_some(),
        "the later a.txt stays in the Trash"
    );
    assert_eq!(bytes_of_trash_entry(&later_id), b"later-version".to_vec());
    assert!(trash_entry_by_id(&deleted_id).is_none());

    // Redo trashes the restored files; the later entry is still untouched.
    history.redo().unwrap();
    assert!(!a.exists() && !b.exists());
    assert_eq!(bytes_of_trash_entry(&later_id), b"later-version".to_vec());
}

#[test]
fn undo_reports_a_purged_delete_and_restores_the_other_items() {
    let Some(root) = std::env::var_os("FM_TRASH_UNDO_PURGED_ROOT").map(PathBuf::from) else {
        let root = scratch_dir("trash-undo-purged");
        spawn_in_isolated_trash(
            "undo::tests::undo_reports_a_purged_delete_and_restores_the_other_items",
            "FM_TRASH_UNDO_PURGED_ROOT",
            &root,
        );
        return;
    };
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (a, b) = (work.join("a.txt"), work.join("b.txt"));
    std::fs::write(&a, "purged-version").unwrap();
    std::fs::write(&b, "survivor-version").unwrap();
    let (undo, result) = trash_with_undo(&[a.clone(), b.clone()]);
    result.unwrap();
    let undo = undo.unwrap();
    let deleted_id = trash_id_for(&a, &undo);

    // An unrelated later a.txt in the Trash, then the recorded a.txt entry is purged.
    std::fs::write(&a, "later-version").unwrap();
    let (later, result) = trash_with_undo(std::slice::from_ref(&a));
    result.unwrap();
    let later_id = trash_id_for(&a, &later.unwrap());
    assert_ne!(later_id, deleted_id);
    file_manager_platform::purge_trash_items(std::slice::from_ref(&deleted_id)).unwrap();
    assert!(trash_entry_by_id(&deleted_id).is_none());

    let mut history = UndoHistory::default();
    history.push(undo);
    let err = history.undo().unwrap_err();
    assert!(err.contains("Restored 1 of 2 items."), "{err}");
    assert!(err.contains("No longer in the Trash:"), "{err}");
    assert!(err.contains("a.txt"), "{err}");
    assert!(
        err.contains("Removed from the undo list: Move 2 items to Trash."),
        "{err}"
    );
    // The missing entry is reported without touching the later a.txt; b still came back.
    assert!(!a.exists());
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "survivor-version");
    assert_eq!(bytes_of_trash_entry(&later_id), b"later-version".to_vec());
    assert_eq!(history.undo().unwrap_err(), "Nothing to undo.");
}

#[test]
fn undo_does_not_restore_a_delete_reusing_a_purged_trashinfo_id() {
    let Some(root) = std::env::var_os("FM_TRASH_UNDO_REUSED_ROOT").map(PathBuf::from) else {
        let root = scratch_dir("trash-undo-reused");
        spawn_in_isolated_trash(
            "undo::tests::undo_does_not_restore_a_delete_reusing_a_purged_trashinfo_id",
            "FM_TRASH_UNDO_REUSED_ROOT",
            &root,
        );
        return;
    };
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let a = work.join("a.txt");
    std::fs::write(&a, "purged-version").unwrap();
    let (undo, result) = trash_with_undo(std::slice::from_ref(&a));
    result.unwrap();
    let undo = undo.unwrap();
    let deleted_id = trash_id_for(&a, &undo);
    file_manager_platform::purge_trash_items(std::slice::from_ref(&deleted_id)).unwrap();
    assert!(
        file_manager_platform::list_trash_items()
            .unwrap()
            .is_empty()
    );

    // The next Delete of the same path reuses the freed .trashinfo name, with new bytes.
    std::fs::write(&a, "replacement-version").unwrap();
    let (replacement, result) = trash_with_undo(std::slice::from_ref(&a));
    result.unwrap();
    let replacement_id = trash_id_for(&a, &replacement.unwrap());
    assert_eq!(replacement_id, deleted_id);
    assert_eq!(
        bytes_of_trash_entry(&replacement_id),
        b"replacement-version".to_vec()
    );

    let mut history = UndoHistory::default();
    history.push(undo);
    let err = history.undo().unwrap_err();
    assert!(err.contains("No longer in the Trash:"), "{err}");
    assert!(err.contains("a.txt"), "{err}");
    assert!(
        err.contains("Removed from the undo list: Move \"a.txt\" to Trash."),
        "{err}"
    );
    // The replacement stays in the Trash; it is not restored in place of the purged file.
    assert!(!a.exists());
    assert!(trash_entry_by_id(&replacement_id).is_some());
    assert_eq!(
        bytes_of_trash_entry(&replacement_id),
        b"replacement-version".to_vec()
    );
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
    .execute_undo()
    .unwrap_err();
    let link_kept = folder.symlink_metadata().unwrap().file_type().is_symlink();

    // A created file that is gone: an error, not "undone".
    let file = dir.join("gone.txt");
    let gone = UndoAction::CreateFile { path: file }.execute_undo();

    // An empty created folder is removed.
    let empty = dir.join("empty");
    std::fs::create_dir(&empty).unwrap();
    let undone = UndoAction::CreateDir {
        path: empty.clone(),
    }
    .execute_undo();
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
