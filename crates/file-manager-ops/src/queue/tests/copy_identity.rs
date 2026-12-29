//! Copy undo must not trash a different item at a copied path.

use super::*;

fn private_trash(test: &str) -> Option<PathBuf> {
    crate::private_trash(module_path!(), test)
}

fn trash_contents() -> Vec<(PathBuf, Vec<u8>)> {
    file_manager_platform::list_trash_items()
        .unwrap()
        .into_iter()
        .map(|item| {
            let info = Path::new(&item.id);
            let trash = info.parent().unwrap().parent().unwrap();
            let data = trash.join("files").join(info.file_stem().unwrap());
            (item.original_path, fs::read(data).unwrap())
        })
        .collect()
}

fn copy_pair(root: &Path, answer: impl FnMut() -> ConflictResolution) -> crate::UndoHistory {
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    let sources = vec![src.join("a.txt"), src.join("b.txt")];
    fs::write(&sources[0], b"copy a").unwrap();
    fs::write(&sources[1], b"copy b").unwrap();
    let (status, undo, _) = run_with_conflicts(TransferKind::Copy, sources, dst, answer);
    assert_eq!(status, TransferStatus::Completed);
    let mut history = crate::UndoHistory::default();
    history.push(undo.unwrap());
    history
}

fn replace_with_unrelated(path: &Path) {
    let staging = path.with_extension("staging");
    fs::write(&staging, b"unrelated").unwrap();
    fs::rename(staging, path).unwrap();
}

#[test]
fn a_replaced_second_copy_stops_undo_before_the_first_is_trashed() {
    let Some(root) = private_trash("a_replaced_second_copy_stops_undo_before_the_first_is_trashed")
    else {
        return;
    };
    let mut history = copy_pair(&root, || panic!("unexpected conflict"));
    let target = root.join("dst/b.txt");
    replace_with_unrelated(&target);
    let err = history.undo().unwrap_err();
    assert!(err.contains(&target.display().to_string()), "{err}");
    assert_eq!(fs::read(root.join("dst/a.txt")).unwrap(), b"copy a");
    assert_eq!(fs::read(target).unwrap(), b"unrelated");
    assert_eq!(fs::read(root.join("src/b.txt")).unwrap(), b"copy b");
    assert!(trash_contents().is_empty());
}

#[test]
fn a_copy_replaced_during_a_later_conflict_is_not_trashed() {
    let Some(root) = private_trash("a_copy_replaced_during_a_later_conflict_is_not_trashed") else {
        return;
    };
    let dst = root.join("dst");
    fs::create_dir(&dst).unwrap();
    let first = dst.join("a.txt");
    let second = dst.join("b.txt");
    fs::write(&second, b"old b").unwrap();
    let mut history = copy_pair(&root, || {
        assert_eq!(fs::read(&first).unwrap(), b"copy a");
        replace_with_unrelated(&first);
        ConflictResolution::Overwrite
    });
    let err = history.undo().unwrap_err();
    assert!(err.contains(&first.display().to_string()), "{err}");
    assert_eq!(fs::read(first).unwrap(), b"unrelated");
    assert_eq!(fs::read(&second).unwrap(), b"copy b");
    assert_eq!(trash_contents(), [(second, b"old b".to_vec())]);
}

#[test]
fn a_dangling_link_at_a_copied_path_blocks_undo() {
    let Some(root) = private_trash("a_dangling_link_at_a_copied_path_blocks_undo") else {
        return;
    };
    let mut history = copy_pair(&root, || panic!("unexpected conflict"));
    let target = root.join("dst/b.txt");
    let missing = root.join("missing");
    let link = root.join("link");
    std::os::unix::fs::symlink(&missing, &link).unwrap();
    fs::rename(link, &target).unwrap();
    let err = history.undo().unwrap_err();
    assert!(err.contains(&target.display().to_string()), "{err}");
    assert_eq!(fs::read(root.join("dst/a.txt")).unwrap(), b"copy a");
    assert_eq!(fs::read_link(target).unwrap(), missing);
    assert!(trash_contents().is_empty());
}

#[test]
fn undo_skips_a_missing_copy_and_preserves_in_place_edits_for_redo() {
    let Some(root) =
        private_trash("undo_skips_a_missing_copy_and_preserves_in_place_edits_for_redo")
    else {
        return;
    };
    let mut history = copy_pair(&root, || panic!("unexpected conflict"));
    let a = root.join("dst/a.txt");
    let b = root.join("dst/b.txt");
    fs::write(&a, b"edited").unwrap();
    fs::remove_file(&b).unwrap();
    history.undo().unwrap();
    assert!(!a.exists() && !b.exists());
    assert_eq!(trash_contents(), [(a.clone(), b"edited".to_vec())]);
    history.redo().unwrap();
    assert_eq!(fs::read(&a).unwrap(), b"edited");
    assert!(!b.exists());
    replace_with_unrelated(&a);
    assert!(history.undo().unwrap_err().contains("a.txt"));
    assert_eq!(fs::read(a).unwrap(), b"unrelated");
    assert!(trash_contents().is_empty());
}

/// Two files named `a` and two folders named `dir`, from different folders, copied in one job
/// with Overwrite. Undo stopped with "another item is at" for its own second copy.
#[test]
fn undo_of_a_copy_of_items_with_the_same_name_restores_the_destination() {
    let test = "undo_of_a_copy_of_items_with_the_same_name_restores_the_destination";
    let Some(root) = crate::private_trash(module_path!(), test) else {
        return;
    };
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
}
