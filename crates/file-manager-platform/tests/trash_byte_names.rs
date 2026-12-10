//! Trash items whose names are not UTF-8, under a private `XDG_DATA_HOME`. This file holds one
//! test so the environment change cannot reach another test.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

fn trash_item(trash: &Path, stored_as: &[u8], original: &Path) {
    let stored_as = OsStr::from_bytes(stored_as);
    std::fs::write(trash.join("files").join(stored_as), "x").unwrap();
    let mut info_name = stored_as.to_os_string();
    info_name.push(".trashinfo");
    // The spec percent-encodes the path; byte 0xE9 is `%E9`.
    let encoded: String = original
        .as_os_str()
        .as_bytes()
        .iter()
        .map(|&b| {
            if b.is_ascii_alphanumeric() || b"/._-".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    std::fs::write(
        trash.join("info").join(info_name),
        format!("[Trash Info]\nPath={encoded}\nDeletionDate=2026-01-01T10:00:00\n"),
    )
    .unwrap();
}

/// `caf\xe9.txt` and `caf\xe8.txt` show as the same text but are two items: deleting one
/// leaves the other, and deleting an item that is already gone is an error, not a success.
#[test]
fn one_of_two_names_that_differ_only_in_non_utf8_bytes_is_deleted_alone() {
    let root = std::env::temp_dir().join(format!("fm-trash-bytes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let trash = root.join("data/Trash");
    std::fs::create_dir_all(trash.join("files")).unwrap();
    std::fs::create_dir_all(trash.join("info")).unwrap();
    let orig = root.join("orig");
    // SAFETY: the only test in this binary; nothing else reads the environment concurrently.
    unsafe { std::env::set_var("XDG_DATA_HOME", root.join("data")) };
    for name in [&b"caf\xe9.txt"[..], &b"caf\xe8.txt"[..]] {
        trash_item(&trash, name, &orig.join(OsStr::from_bytes(name)));
    }
    let items = file_manager_platform::list_trash_items().unwrap();
    assert_eq!(items.len(), 2);
    let first = items[0].id.clone();

    assert_eq!(
        file_manager_platform::purge_trash_items(std::slice::from_ref(&first)),
        Ok(1)
    );
    let left = file_manager_platform::list_trash_items().unwrap();
    assert_eq!(left.len(), 1, "only the chosen item is deleted");
    assert_ne!(left[0].id, first);

    let gone = file_manager_platform::purge_trash_items(&[first]).unwrap_err();
    assert!(gone.contains("no longer in the Trash"), "{gone}");
    std::fs::remove_dir_all(&root).unwrap();
}
