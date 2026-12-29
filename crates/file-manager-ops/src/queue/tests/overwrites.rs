//! Overwrite trashes the old file first: copy, move, merged folder, and failures.

use super::*;

/// Runs one isolated-Trash overwrite scenario (`test` is the test function's name) in a child
/// process whose `XDG_DATA_HOME` is a scratch folder, so the test Trash is not the user's (as
/// in `undo::tests`).
fn run_isolated_trash(test: &str, root: &Path, scenario: impl FnOnce(&Path) -> bool) -> bool {
    let root = std::env::var_os("FM_OVERWRITE_TRASH_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.to_path_buf());
    if std::env::var_os("FM_OVERWRITE_TRASH_ROOT").is_none() {
        // The libtest name: this module's path without the crate name.
        let (_, module) = module_path!().split_once("::").unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("{module}::{test}"), "--nocapture"])
            .env("FM_OVERWRITE_TRASH_ROOT", &root)
            .env("XDG_DATA_HOME", root.join("data"))
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        // A wrong test name runs nothing and still exits 0.
        assert!(
            out.status.success() && log.contains("test result: ok. 1 passed"),
            "{log}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return true;
    }
    scenario(&root)
}

/// The newest Trash info file for `path` in this test's private Trash.
fn trash_info_path(path: &Path) -> Option<PathBuf> {
    file_manager_platform::list_trash_items()
        .unwrap()
        .into_iter()
        .find(|item| item.original_path == path)
        .map(|item| item.id.into())
}

fn trash_payload_path(path: &Path) -> Option<PathBuf> {
    let info = trash_info_path(path)?;
    let trash = info.parent().unwrap().parent().unwrap();
    Some(trash.join("files").join(info.file_stem().unwrap()))
}

/// The newest item the test Trash holds for `path`, read back as bytes to compare.
fn trashed_content(path: &Path) -> Option<Vec<u8>> {
    Some(fs::read(trash_payload_path(path)?).unwrap())
}

/// A scratch folder for one isolated-Trash scenario; removed before it runs in the child.
fn trash_scenario_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "file_manager_overwrite_{name}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    root
}

/// Copy with Overwrite: the old file is in the Trash, the new one at the destination;
/// undo restores the old and trashes the new; redo puts the new back.
#[test]
fn an_overwriting_copy_trashes_the_old_file_and_undo_restores_it() {
    let root = trash_scenario_root("copy");
    let ok = run_isolated_trash(
        "an_overwriting_copy_trashes_the_old_file_and_undo_restores_it",
        &root,
        |root| {
            let (_, target, mut history) = overwrite_for_history(root, TransferKind::Copy);
            assert_eq!(trashed_content(&target).unwrap(), b"old");
            assert_eq!(history.peek_undo().unwrap().label(), "Copy 1 item");
            history.undo().unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"old");
            assert_eq!(trashed_content(&target).unwrap(), b"new");
            history.redo().unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"new");
            assert_eq!(trashed_content(&target).unwrap(), b"old");
            history.undo().unwrap();
            assert_eq!(fs::read(target).unwrap(), b"old");
            let _ = fs::remove_dir_all(root);
            true
        },
    );
    assert!(ok);
}

/// Move with Overwrite: undo moves the new file back and restores the old one; redo
/// trashes the old one again and moves the new one back.
#[test]
fn an_overwriting_move_trashes_the_old_file_and_undo_restores_it() {
    let root = trash_scenario_root("move");
    let ok = run_isolated_trash(
        "an_overwriting_move_trashes_the_old_file_and_undo_restores_it",
        &root,
        |root| {
            let (source, target, mut history) = overwrite_for_history(root, TransferKind::Move);
            assert!(!source.exists());
            assert_eq!(trashed_content(&target).unwrap(), b"old");
            history.undo().unwrap();
            assert_eq!(fs::read(&source).unwrap(), b"new");
            assert_eq!(fs::read(&target).unwrap(), b"old");
            history.redo().unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"new");
            assert!(!source.exists());
            assert_eq!(trashed_content(&target).unwrap(), b"old");
            let _ = fs::remove_dir_all(root);
            true
        },
    );
    assert!(ok);
}

/// Trashing the destination can succeed even though the source cannot be renamed.
#[test]
fn a_denied_move_restores_only_its_own_destination() {
    use std::os::unix::fs::PermissionsExt;
    let root = trash_scenario_root("denied_move");
    assert!(run_isolated_trash(
        "a_denied_move_restores_only_its_own_destination",
        &root,
        |root| {
            let src = root.join("src");
            let locked = root.join("locked");
            let dst = root.join("dst");
            for dir in [&src, &locked, &dst] {
                fs::create_dir_all(dir).unwrap();
            }
            fs::write(src.join("a"), b"new a").unwrap();
            fs::write(locked.join("b"), b"new b").unwrap();
            fs::write(dst.join("a"), b"old a").unwrap();
            fs::write(dst.join("b"), b"old b").unwrap();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
            let (status, undo, prompts) = run_answering(
                TransferKind::Move,
                vec![src.join("a"), locked.join("b")],
                dst.clone(),
                ConflictResolution::Overwrite,
            );
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(prompts, 2);
            assert!(
                matches!(&status, TransferStatus::Failed(e) if e.contains("locked/b")),
                "{status:?}"
            );
            assert_eq!(fs::read(locked.join("b")).unwrap(), b"new b");
            assert_eq!(fs::read(dst.join("b")).unwrap(), b"old b");
            assert_eq!(fs::read(dst.join("a")).unwrap(), b"new a");
            let mut history = crate::UndoHistory::default();
            history.push(undo.unwrap());
            history.undo().unwrap();
            assert_eq!(fs::read(src.join("a")).unwrap(), b"new a");
            assert_eq!(fs::read(dst.join("a")).unwrap(), b"old a");
            assert_eq!(fs::read(dst.join("b")).unwrap(), b"old b");
            fs::remove_dir_all(root).unwrap();
            true
        },
    ));
}

/// An overwriting move and copy, each undone, then made unredoable (the moved file
/// deleted; the copy purged from the Trash): redo fails before it trashes anything, so
/// the old files undo restored stay in place.
#[test]
fn a_redo_that_cannot_finish_leaves_the_restored_files_in_place() {
    let root = trash_scenario_root("redo_blocked");
    let ok = run_isolated_trash(
        "a_redo_that_cannot_finish_leaves_the_restored_files_in_place",
        &root,
        |root| {
            let (src, dst) = (root.join("src"), root.join("dst"));
            fs::create_dir_all(&src).unwrap();
            fs::create_dir_all(&dst).unwrap();
            fs::write(src.join("m.txt"), b"new move").unwrap();
            fs::write(dst.join("m.txt"), b"old move").unwrap();
            fs::write(src.join("c.txt"), b"new copy").unwrap();
            fs::write(dst.join("c.txt"), b"old copy").unwrap();
            let mut history = crate::UndoHistory::default();
            for (kind, name) in [(TransferKind::Move, "m.txt"), (TransferKind::Copy, "c.txt")] {
                let (status, undo, _) = run_answering(
                    kind,
                    vec![src.join(name)],
                    dst.clone(),
                    ConflictResolution::Overwrite,
                );
                assert!(matches!(status, TransferStatus::Completed), "{status:?}");
                history.push(undo.unwrap());
            }
            history.undo().unwrap();
            history.undo().unwrap();
            fs::remove_file(src.join("m.txt")).unwrap();
            let copy = trash_info_path(&dst.join("c.txt")).unwrap();
            file_manager_platform::purge_trash_items(&[copy.into_os_string()]).unwrap();
            let err = history.redo().unwrap_err();
            assert!(err.contains("m.txt"), "{err}");
            let err = history.redo().unwrap_err();
            assert!(err.contains("Trash"), "{err}");
            assert_eq!(fs::read(dst.join("m.txt")).unwrap(), b"old move");
            assert_eq!(fs::read(dst.join("c.txt")).unwrap(), b"old copy");
            assert!(
                file_manager_platform::list_trash_items()
                    .unwrap()
                    .is_empty(),
                "nothing went to the Trash"
            );
            let _ = fs::remove_dir_all(root);
            true
        },
    );
    assert!(ok);
}

/// Undo, redo, undo of an overwriting move while another file of the same name went to
/// the Trash in between (it takes the Trash slot the old file had): the second undo
/// restores the old file, not the other one.
#[test]
fn a_second_undo_restores_the_replaced_file_the_redo_trashed() {
    let root = trash_scenario_root("undo_twice");
    let ok = run_isolated_trash(
        "a_second_undo_restores_the_replaced_file_the_redo_trashed",
        &root,
        |root| {
            let (src, dst, other) = (root.join("src"), root.join("dst"), root.join("other"));
            for dir in [&src, &dst, &other] {
                fs::create_dir_all(dir).unwrap();
            }
            fs::write(src.join("a.txt"), b"new").unwrap();
            fs::write(dst.join("a.txt"), b"old").unwrap();
            fs::write(other.join("a.txt"), b"other").unwrap();
            let (status, undo, _) = run_answering(
                TransferKind::Move,
                vec![src.join("a.txt")],
                dst.clone(),
                ConflictResolution::Overwrite,
            );
            assert!(matches!(status, TransferStatus::Completed), "{status:?}");
            let mut history = crate::UndoHistory::default();
            history.push(undo.unwrap());
            history.undo().unwrap();
            file_manager_platform::move_to_trash(&[other.join("a.txt")]).unwrap();
            history.redo().unwrap();
            history.undo().unwrap();
            assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"old");
            assert_eq!(fs::read(src.join("a.txt")).unwrap(), b"new");
            assert!(
                !other.join("a.txt").exists(),
                "the other file stays in the Trash"
            );
            let _ = fs::remove_dir_all(root);
            true
        },
    );
    assert!(ok);
}

/// A file overwritten inside a merged folder is trashed first and restored by undo,
/// like a top-level overwrite; what was not overwritten stays put.
#[test]
fn an_overwritten_file_in_a_merged_folder_is_restored_by_undo() {
    let root = trash_scenario_root("merged");
    let ok = run_isolated_trash(
        "an_overwritten_file_in_a_merged_folder_is_restored_by_undo",
        &root,
        |root| {
            let (src, dst) = (root.join("src"), root.join("dst"));
            fs::create_dir_all(src.join("folder")).unwrap();
            fs::create_dir_all(dst.join("folder")).unwrap();
            fs::write(src.join("folder/report.txt"), b"new report").unwrap();
            fs::write(src.join("folder/added.txt"), b"added").unwrap();
            fs::write(dst.join("folder/report.txt"), b"old report").unwrap();
            fs::write(dst.join("folder/kept.txt"), b"kept").unwrap();
            let (status, undo, prompts) = run_answering(
                TransferKind::Copy,
                vec![src.join("folder")],
                dst.clone(),
                ConflictResolution::Overwrite,
            );
            assert!(matches!(status, TransferStatus::Completed), "{status:?}");
            assert_eq!(prompts, 1);
            assert_eq!(
                fs::read(dst.join("folder/report.txt")).unwrap(),
                b"new report"
            );
            assert_eq!(
                trashed_content(&dst.join("folder/report.txt")).unwrap(),
                b"old report",
                "old file in the Trash"
            );
            let mut history = crate::UndoHistory::default();
            history.push(undo.unwrap());
            history.undo().unwrap();
            assert_eq!(
                fs::read(dst.join("folder/report.txt")).unwrap(),
                b"old report",
                "undo restores the old file"
            );
            assert!(
                !dst.join("folder/added.txt").exists(),
                "undo removes the added file"
            );
            assert_eq!(fs::read(dst.join("folder/kept.txt")).unwrap(), b"kept");
            let _ = fs::remove_dir_all(root);
            true
        },
    );
    assert!(ok);
}

/// Overwrite when the Trash refuses the old file (its folder locked): the item fails
/// naming it, the old file stays, and the other items go on.
#[test]
fn an_overwrite_that_cannot_trash_the_old_file_fails_without_replacing_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = trash_scenario_root("blocked");
    let ok = run_isolated_trash(
        "an_overwrite_that_cannot_trash_the_old_file_fails_without_replacing_it",
        &root,
        |root| {
            // dst1 holds only the clashing old a.txt and is locked, so trashing it (and
            // placing the new copy there) fails; dst2 is unlocked, so b.txt still copies.
            let (src, dst1, dst2) = (root.join("src"), root.join("dst1"), root.join("dst2"));
            fs::create_dir_all(&src).unwrap();
            fs::create_dir_all(&dst1).unwrap();
            fs::create_dir_all(&dst2).unwrap();
            fs::write(src.join("a.txt"), b"new a").unwrap();
            fs::write(dst1.join("a.txt"), b"old a").unwrap();
            fs::set_permissions(&dst1, fs::Permissions::from_mode(0o555)).unwrap();
            // Whether the lock matters here (root ignores modes): probe with a rename.
            let probe = root.join("probe.txt");
            let blocked = fs::rename(dst1.join("a.txt"), &probe).is_err();
            if !blocked {
                // The lock did not block the move; put a.txt back and unlock.
                if probe.exists() {
                    fs::rename(&probe, dst1.join("a.txt")).unwrap();
                }
            }
            // Copy a.txt into the locked dst1, then b.txt into the unlocked dst2.
            fs::write(src.join("b.txt"), b"new b").unwrap();
            let (status, undo, _) = run_answering(
                TransferKind::Copy,
                vec![src.join("a.txt")],
                dst1.clone(),
                ConflictResolution::Overwrite,
            );
            let (status_b, _, _) = run_answering(
                TransferKind::Copy,
                vec![src.join("b.txt")],
                dst2.clone(),
                ConflictResolution::Overwrite,
            );
            fs::set_permissions(&dst1, fs::Permissions::from_mode(0o755)).unwrap();
            if !blocked {
                // Root or a mode-ignoring filesystem: the case does not exist here.
                assert_eq!(fs::read(dst1.join("a.txt")).unwrap(), b"new a");
                let _ = fs::remove_dir_all(root);
                return true;
            }
            let old_kept = fs::read(dst1.join("a.txt"));
            let other_copied = fs::read(dst2.join("b.txt"));
            assert!(
                matches!(&status, TransferStatus::Failed(err) if err.contains("a.txt")),
                "{status:?}"
            );
            assert!(
                matches!(status_b, TransferStatus::Completed),
                "{status_b:?}"
            );
            assert_eq!(old_kept.unwrap(), b"old a", "old file not replaced");
            assert_eq!(other_copied.unwrap(), b"new b", "the other item went on");
            let _ = undo;
            let _ = fs::remove_dir_all(root);
            true
        },
    );
    assert!(ok);
}

/// A completed overwrite and the history entry it produced.
fn overwrite_for_history(
    root: &Path,
    kind: TransferKind,
) -> (PathBuf, PathBuf, crate::UndoHistory) {
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    let source = src.join("a.txt");
    let target = dst.join("a.txt");
    fs::write(&source, b"new").unwrap();
    fs::write(&target, b"old").unwrap();
    let (status, undo, _) = run_answering(
        kind,
        vec![source.clone()],
        dst,
        ConflictResolution::Overwrite,
    );
    assert!(matches!(status, TransferStatus::Completed), "{status:?}");
    assert_eq!(fs::read(&target).unwrap(), b"new");
    let mut history = crate::UndoHistory::default();
    history.push(undo.unwrap());
    (source, target, history)
}

/// An existing Trash entry can have a later timestamp after a clock correction.
fn seed_other_version(target: &Path) -> PathBuf {
    let info = file_manager_platform::home_trash_info_dir().unwrap();
    let data = info.parent().unwrap().join("files/other.txt");
    fs::create_dir_all(&info).unwrap();
    fs::create_dir_all(data.parent().unwrap()).unwrap();
    fs::write(&data, b"unrelated").unwrap();
    fs::write(
        info.join("other.txt.trashinfo"),
        format!(
            "[Trash Info]\nPath={}\nDeletionDate=2099-01-01T01:02:03\n",
            target.display()
        ),
    )
    .unwrap();
    data
}

#[test]
fn overwrite_history_ignores_an_existing_trash_entry_with_a_later_date() {
    let root = trash_scenario_root("clock_change");
    assert!(run_isolated_trash(
        "overwrite_history_ignores_an_existing_trash_entry_with_a_later_date",
        &root,
        |root| {
            let unrelated = seed_other_version(&root.join("dst/a.txt"));
            let (_, target, mut history) = overwrite_for_history(root, TransferKind::Copy);
            history.undo().unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"old");
            history.redo().unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"new");
            history.undo().unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"old");
            assert_eq!(fs::read(unrelated).unwrap(), b"unrelated");
            fs::remove_dir_all(root).unwrap();
            true
        },
    ));
}

#[test]
fn move_undo_leaves_the_destination_in_place_when_a_trash_id_is_reused() {
    let root = trash_scenario_root("move_reused");
    assert!(run_isolated_trash(
        "move_undo_leaves_the_destination_in_place_when_a_trash_id_is_reused",
        &root,
        |root| {
            let (source, target, mut history) = overwrite_for_history(root, TransferKind::Move);
            let info = trash_info_path(&target).unwrap();
            let data = trash_payload_path(&target).unwrap();
            fs::rename(seed_other_version(&target), &data).unwrap();
            fs::rename(info.with_file_name("other.txt.trashinfo"), info).unwrap();
            assert!(history.undo().unwrap_err().contains("a.txt"));
            assert_eq!(fs::read(target).unwrap(), b"new");
            assert!(!source.exists());
            assert_eq!(fs::read(data).unwrap(), b"unrelated");
            fs::remove_dir_all(root).unwrap();
            true
        },
    ));
}

#[test]
fn undo_keeps_the_moved_file_in_place_when_the_trash_is_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let root = trash_scenario_root("restore_denied");
    assert!(run_isolated_trash(
        "undo_keeps_the_moved_file_in_place_when_the_trash_is_read_only",
        &root,
        |root| {
            let (source, target, mut history) = overwrite_for_history(root, TransferKind::Move);
            let original = trash_payload_path(&target).unwrap();
            let unrelated = seed_other_version(&target);
            for folder in [root.join("data/Trash/info"), root.join("data/Trash/files")] {
                let mut attempt = crate::UndoHistory::default();
                attempt.push(history.peek_undo().unwrap().clone());
                fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
                let result = attempt.undo();
                fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
                let err = result.unwrap_err();
                assert!(
                    err.contains("Permission denied") && err.contains("a.txt"),
                    "{err}"
                );
                assert!(
                    !source.exists(),
                    "undo moved the file before checking the Trash"
                );
                assert_eq!(fs::read(&target).unwrap(), b"new");
                assert_eq!(fs::read(&original).unwrap(), b"old");
                assert_eq!(fs::read(&unrelated).unwrap(), b"unrelated");
            }
            history.undo().unwrap();
            assert_eq!(fs::read(target).unwrap(), b"old");
            fs::remove_dir_all(root).unwrap();
            true
        },
    ));
}

#[test]
fn denied_move_redo_puts_the_destination_back() {
    use std::os::unix::fs::PermissionsExt;
    let root = trash_scenario_root("move_redo_denied");
    assert!(run_isolated_trash(
        "denied_move_redo_puts_the_destination_back",
        &root,
        |root| {
            let (source, target, mut history) = overwrite_for_history(root, TransferKind::Move);
            history.undo().unwrap();
            let unrelated = seed_other_version(&target);
            let parent = source.parent().unwrap();
            fs::set_permissions(parent, fs::Permissions::from_mode(0o500)).unwrap();
            let result = history.redo();
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).unwrap();
            let err = result.unwrap_err();
            assert!(err.contains("Permission denied"), "{err}");
            assert_eq!(fs::read(source).unwrap(), b"new");
            assert_eq!(fs::read(&target).unwrap(), b"old");
            assert_eq!(fs::read(unrelated).unwrap(), b"unrelated");
            assert_eq!(file_manager_platform::list_trash_items().unwrap().len(), 1);
            assert_eq!(history.redo().unwrap_err(), "Nothing to redo.");
            fs::remove_dir_all(root).unwrap();
            true
        },
    ));
}

fn copy_into_two_folders(root: &Path) -> (PathBuf, crate::UndoHistory) {
    let (src, dst) = (root.join("src"), root.join("dst"));
    for name in ["first", "locked"] {
        fs::create_dir_all(src.join(name)).unwrap();
        fs::create_dir_all(dst.join(name)).unwrap();
        fs::write(src.join(name).join("a"), b"new").unwrap();
        fs::write(dst.join(name).join("a"), format!("old {name}")).unwrap();
    }
    let (status, undo, _) = run_answering(
        TransferKind::Copy,
        vec![src.join("first"), src.join("locked")],
        dst.clone(),
        ConflictResolution::Overwrite,
    );
    assert_eq!(status, TransferStatus::Completed);
    let mut history = crate::UndoHistory::default();
    history.push(undo.unwrap());
    (dst, history)
}

#[test]
fn denied_copy_undo_puts_back_the_first_copy_when_the_second_is_locked() {
    use std::os::unix::fs::PermissionsExt;
    let root = trash_scenario_root("copy_undo_locked");
    assert!(run_isolated_trash(
        "denied_copy_undo_puts_back_the_first_copy_when_the_second_is_locked",
        &root,
        |root| {
            let (dst, mut history) = copy_into_two_folders(root);
            let locked = dst.join("locked");
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
            let result = history.undo();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
            let err = result.unwrap_err();
            assert!(err.contains("locked/a"), "{err}");
            assert_eq!(fs::read(dst.join("first/a")).unwrap(), b"new");
            assert_eq!(fs::read(locked.join("a")).unwrap(), b"new");
            assert_eq!(trashed_content(&dst.join("first/a")).unwrap(), b"old first");
            assert_eq!(history.redo().unwrap_err(), "Nothing to redo.");
            fs::remove_dir_all(root).unwrap();
            true
        },
    ));
}

#[test]
fn denied_copy_redo_puts_back_the_first_destination_when_the_second_is_locked() {
    use std::os::unix::fs::PermissionsExt;
    let root = trash_scenario_root("copy_redo_locked");
    assert!(run_isolated_trash(
        "denied_copy_redo_puts_back_the_first_destination_when_the_second_is_locked",
        &root,
        |root| {
            let (dst, mut history) = copy_into_two_folders(root);
            history.undo().unwrap();
            let locked = dst.join("locked");
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
            let result = history.redo();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
            let err = result.unwrap_err();
            assert!(err.contains("locked/a"), "{err}");
            assert_eq!(fs::read(dst.join("first/a")).unwrap(), b"old first");
            assert_eq!(fs::read(locked.join("a")).unwrap(), b"old locked");
            assert_eq!(trashed_content(&dst.join("first/a")).unwrap(), b"new");
            fs::remove_dir_all(root).unwrap();
            true
        },
    ));
}

#[test]
fn an_undo_that_cannot_restore_the_replaced_file_names_the_item() {
    let root = trash_scenario_root("unrestorable");
    assert!(run_isolated_trash(
        "an_undo_that_cannot_restore_the_replaced_file_names_the_item",
        &root,
        |root| {
            let (source, target, mut history) = overwrite_for_history(root, TransferKind::Copy);
            // Leave the info record, but delete the data it names.
            fs::remove_file(trash_payload_path(&target).unwrap()).unwrap();
            let err = history.undo().unwrap_err();
            assert!(err.contains("a.txt"), "{err}");
            assert!(!err.contains("is still in the Trash"), "{err}");
            assert!(
                err.ends_with("Removed from the undo list: Copy 1 item."),
                "{err}"
            );
            assert_eq!(history.undo().unwrap_err(), "Nothing to undo.");
            assert_eq!(fs::read(target).unwrap(), b"new");
            assert_eq!(fs::read(source).unwrap(), b"new");
            fs::remove_dir_all(root).unwrap();
            true
        },
    ));
}

#[test]
fn a_move_undo_that_cannot_restore_the_replaced_file_names_the_item() {
    let root = trash_scenario_root("move_unrestorable");
    assert!(run_isolated_trash(
        "a_move_undo_that_cannot_restore_the_replaced_file_names_the_item",
        &root,
        |root| {
            let (source, target, mut history) = overwrite_for_history(root, TransferKind::Move);
            let old = trash_info_path(&target).unwrap();
            file_manager_platform::purge_trash_items(&[old.into_os_string()]).unwrap();
            let err = history.undo().unwrap_err();
            assert!(err.contains("a.txt"), "{err}");
            assert!(
                err.ends_with("Removed from the undo list: Move 1 item."),
                "{err}"
            );
            assert_eq!(history.undo().unwrap_err(), "Nothing to undo.");
            assert_eq!(fs::read(target).unwrap(), b"new");
            assert!(!source.exists());
            fs::remove_dir_all(root).unwrap();
            true
        },
    ));
}

#[test]
fn redo_keeps_the_original_when_the_copy_moved_away_before_undo() {
    let root = trash_scenario_root("copy_moved_away");
    assert!(run_isolated_trash(
        "redo_keeps_the_original_when_the_copy_moved_away_before_undo",
        &root,
        |root| {
            let (_, target, mut history) = overwrite_for_history(root, TransferKind::Copy);
            let moved = root.join("moved.txt");
            fs::rename(&target, &moved).unwrap();
            history.undo().unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"old");
            let err = history.redo().unwrap_err();
            assert!(err.contains("a.txt"), "{err}");
            assert_eq!(fs::read(target).unwrap(), b"old");
            assert_eq!(fs::read(moved).unwrap(), b"new");
            assert_eq!(history.redo().unwrap_err(), "Nothing to redo.");
            fs::remove_dir_all(root).unwrap();
            true
        },
    ));
}

#[test]
fn a_copy_redo_without_its_trash_payload_names_the_item() {
    let root = trash_scenario_root("copy_redo_payload_gone");
    assert!(run_isolated_trash(
        "a_copy_redo_without_its_trash_payload_names_the_item",
        &root,
        |root| {
            let (source, target, mut history) = overwrite_for_history(root, TransferKind::Copy);
            history.undo().unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"old");
            fs::remove_file(trash_payload_path(&target).unwrap()).unwrap();
            let err = history.redo().unwrap_err();
            assert!(err.contains("a.txt"), "{err}");
            assert!(!err.contains("is still in the Trash"), "{err}");
            assert!(
                err.ends_with("Removed from the redo list: Copy 1 item."),
                "{err}"
            );
            assert_eq!(history.redo().unwrap_err(), "Nothing to redo.");
            assert_eq!(fs::read(target).unwrap(), b"old");
            assert_eq!(fs::read(source).unwrap(), b"new");
            fs::remove_dir_all(root).unwrap();
            true
        },
    ));
}

/// Copy with Overwrite onto links: each link is replaced (the link goes to the Trash), not
/// the file it points to; a dangling link is replaced too.
#[test]
fn copying_onto_a_link_asks_and_replaces_the_link_not_its_target() {
    use std::os::unix::fs::symlink;
    let root = trash_scenario_root("link");
    let ok = run_isolated_trash(
        "copying_onto_a_link_asks_and_replaces_the_link_not_its_target",
        &root,
        |root| {
            let (src, dst, outside) = (root.join("src"), root.join("dst"), root.join("outside"));
            for dir in [&src, &dst, &outside] {
                fs::create_dir_all(dir).unwrap();
            }
            fs::write(src.join("dangling.txt"), b"one").unwrap();
            fs::write(src.join("live.txt"), b"two").unwrap();
            fs::write(outside.join("live-target.txt"), b"keep me").unwrap();
            symlink(outside.join("nothing.txt"), dst.join("dangling.txt")).unwrap();
            symlink(outside.join("live-target.txt"), dst.join("live.txt")).unwrap();

            let (status, _, prompts) = run_answering(
                TransferKind::Copy,
                vec![src.join("dangling.txt"), src.join("live.txt")],
                dst.clone(),
                ConflictResolution::Overwrite,
            );
            assert_eq!(prompts, 2);
            assert_eq!(status, TransferStatus::Completed);
            for name in ["dangling.txt", "live.txt"] {
                assert!(fs::symlink_metadata(dst.join(name)).unwrap().is_file());
            }
            assert_eq!(fs::read(dst.join("dangling.txt")).unwrap(), b"one");
            assert_eq!(fs::read(dst.join("live.txt")).unwrap(), b"two");
            assert_eq!(
                fs::read(outside.join("live-target.txt")).unwrap(),
                b"keep me"
            );
            assert!(!outside.join("nothing.txt").exists());
            fs::remove_dir_all(root).unwrap();
            true
        },
    );
    assert!(ok);
}

/// Two files named `a` and two folders named `dir`, from different folders, copied in one job
/// with Overwrite. Undo stopped with "another item is at" for its own second copy.
#[test]
fn undo_of_a_copy_of_items_with_the_same_name_restores_the_destination() {
    let test = "undo_of_a_copy_of_items_with_the_same_name_restores_the_destination";
    let root = trash_scenario_root("same_name");
    assert!(run_isolated_trash(test, &root, |root| {
        let dst = root.join("dst");
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("a"), b"original").unwrap();
        let mut sources = Vec::new();
        for from in ["one", "two"] {
            let dir = root.join(from).join("dir");
            fs::create_dir_all(dir.join(format!("only {from}"))).unwrap();
            fs::write(dir.join("b"), from).unwrap();
            fs::write(root.join(from).join("a"), from).unwrap();
            sources.extend([root.join(from).join("a"), dir]);
        }
        let (status, undo, prompts) = run_answering(
            TransferKind::Copy,
            sources,
            dst.clone(),
            ConflictResolution::Overwrite,
        );
        assert_eq!((status, prompts), (TransferStatus::Completed, 3));
        let assert_copied = || {
            assert_eq!(fs::read(dst.join("a")).unwrap(), b"two");
            assert_eq!(fs::read(dst.join("dir/b")).unwrap(), b"two");
            assert!(dst.join("dir/only one").is_dir() && dst.join("dir/only two").is_dir());
        };
        assert_copied();
        let mut history = crate::UndoHistory::default();
        history.push(undo.unwrap());
        history.undo().unwrap();
        assert_eq!(fs::read(dst.join("a")).unwrap(), b"original");
        assert!(!dst.join("dir").exists());
        history.redo().unwrap();
        assert_copied();
        fs::remove_dir_all(root).unwrap();
        true
    }));
}
