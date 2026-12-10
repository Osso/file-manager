//! Emptying a Freedesktop Trash under a private `XDG_DATA_HOME`. This file holds one test so
//! the environment change cannot reach another test.

#[test]
fn emptying_the_trash_also_removes_items_the_listing_skips() {
    let root = std::env::temp_dir().join(format!("fm-trash-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let trash = root.join("data/Trash");
    let (files, info) = (trash.join("files"), trash.join("info"));
    std::fs::create_dir_all(files.join("folder/sub")).unwrap();
    std::fs::create_dir_all(&info).unwrap();
    // SAFETY: the only test in this binary; nothing else reads the environment concurrently.
    unsafe { std::env::set_var("XDG_DATA_HOME", root.join("data")) };
    let valid =
        |name: &str| format!("[Trash Info]\nPath=/tmp/{name}\nDeletionDate=2026-01-01T10:00:00\n");
    std::fs::write(files.join("ok.txt"), "x").unwrap();
    std::fs::write(info.join("ok.txt.trashinfo"), valid("ok.txt")).unwrap();
    std::fs::write(files.join("folder/sub/f.txt"), "x").unwrap();
    std::fs::write(info.join("folder.trashinfo"), valid("folder")).unwrap();
    std::fs::write(files.join("bad-header.txt"), "x").unwrap();
    std::fs::write(info.join("bad-header.txt.trashinfo"), "not an info file").unwrap();
    std::fs::write(files.join("no-info.txt"), "x").unwrap();
    std::fs::write(info.join("no-data.txt.trashinfo"), valid("no-data.txt")).unwrap();
    let listed = file_manager_platform::list_trash_items().unwrap().len();

    let emptied = file_manager_platform::empty_trash(|_| {});
    let left = |dir: &std::path::Path| std::fs::read_dir(dir).unwrap().count();
    let (files_left, info_left) = (left(&files), left(&info));
    std::fs::remove_dir_all(&root).unwrap();

    assert!(listed < 5, "the listing skips some of them ({listed})");
    assert_eq!(emptied, Ok(5));
    assert_eq!((files_left, info_left), (0, 0));
}
