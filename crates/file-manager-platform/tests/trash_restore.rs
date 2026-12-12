//! Restoring from a Freedesktop Trash under a private `XDG_DATA_HOME`. This file holds one test
//! so the environment change cannot reach another test.

use std::path::Path;

fn trash_item(trash: &Path, stored_as: &str, original: &Path, deleted: &str, text: &str) {
    std::fs::write(trash.join("files").join(stored_as), text).unwrap();
    std::fs::write(
        trash.join("info").join(format!("{stored_as}.trashinfo")),
        format!(
            "[Trash Info]\nPath={}\nDeletionDate={deleted}\n",
            original.display()
        ),
    )
    .unwrap();
}

/// The Trash library skips an unreadable info directory. The application must
/// distinguish that from a successful listing, even with read but no search access.
fn check_listing_permissions(trash: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let info = trash.join("info");
    for mode in [0o000, 0o400] {
        std::fs::set_permissions(&info, std::fs::Permissions::from_mode(mode)).unwrap();
        let denied = std::fs::read_dir(&info).is_err()
            || info.join("notes.txt.trashinfo").metadata().is_err();
        let result = file_manager_platform::list_trash_items();
        std::fs::set_permissions(&info, std::fs::Permissions::from_mode(0o700)).unwrap();
        if denied {
            let err = result.unwrap_err();
            assert!(err.contains(&info.display().to_string()), "{err}");
            assert!(err.contains("Permission denied"), "{err}");
        } else {
            result.unwrap();
        }
    }
}

#[test]
fn restoring_twins_brings_back_the_newest_and_the_others_and_names_what_stayed() {
    let root = std::env::temp_dir().join(format!("fm-trash-restore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let trash = root.join("data/Trash");
    std::fs::create_dir_all(trash.join("files")).unwrap();
    std::fs::create_dir_all(trash.join("info")).unwrap();
    let orig = root.join("orig");
    // SAFETY: the only test in this binary; nothing else reads the environment concurrently.
    unsafe { std::env::set_var("XDG_DATA_HOME", root.join("data")) };
    trash_item(
        &trash,
        "notes.txt",
        &orig.join("notes.txt"),
        "2026-01-01T10:00:00",
        "old",
    );
    trash_item(
        &trash,
        "notes.2.txt",
        &orig.join("notes.txt"),
        "2026-02-01T10:00:00",
        "new",
    );
    trash_item(
        &trash,
        "other.txt",
        &orig.join("other.txt"),
        "2026-01-15T10:00:00",
        "o",
    );
    check_listing_permissions(&trash);
    let ids: Vec<std::ffi::OsString> = file_manager_platform::list_trash_items()
        .unwrap()
        .into_iter()
        .filter(|item| item.original_parent == orig)
        .map(|item| item.id)
        .collect();
    assert_eq!(ids.len(), 3);

    let err = file_manager_platform::restore_trash_items(&ids).unwrap_err();

    assert!(
        err.starts_with("Restored 2 of 3 items. Not restored: \"notes.txt\""),
        "{err}"
    );
    assert!(err.contains("already exists"), "{err}");
    assert_eq!(
        std::fs::read_to_string(orig.join("notes.txt")).unwrap(),
        "new"
    );
    assert_eq!(
        std::fs::read_to_string(orig.join("other.txt")).unwrap(),
        "o"
    );
    assert!(
        trash.join("files/notes.txt").exists(),
        "the older twin stays in the Trash"
    );
    std::fs::remove_dir_all(&root).unwrap();
}
