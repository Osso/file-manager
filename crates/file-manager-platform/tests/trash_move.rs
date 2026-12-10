//! Trashing under a private `XDG_DATA_HOME`. This file holds one test so the environment change
//! cannot reach another test.

#[test]
fn an_item_that_cannot_be_trashed_does_not_stop_the_rest() {
    // Under the target dir, so the files and the Trash share one filesystem.
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("fm-trash-move-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("data")).unwrap();
    // SAFETY: the only test in this binary; nothing else reads the environment concurrently.
    unsafe { std::env::set_var("XDG_DATA_HOME", root.join("data")) };
    let (a, missing, b) = (
        root.join("a.txt"),
        root.join("missing.txt"),
        root.join("b.txt"),
    );
    std::fs::write(&a, "a").unwrap();
    std::fs::write(&b, "b").unwrap();

    let err =
        file_manager_platform::move_to_trash(&[a.clone(), missing.clone(), b.clone()]).unwrap_err();

    assert!(
        err.starts_with("Moved 2 of 3 item(s) to Trash. Not moved: \""),
        "{err}"
    );
    assert!(err.contains("missing.txt"), "{err}");
    assert!(!a.exists() && !b.exists());
    let trashed = std::fs::read_dir(root.join("data/Trash/files"))
        .unwrap()
        .count();
    assert_eq!(trashed, 2);
    std::fs::remove_dir_all(&root).unwrap();
}
