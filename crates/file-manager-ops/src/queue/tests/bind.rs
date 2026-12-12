//! A bind-mounted folder is the same directory as its source, whatever its path.

use super::*;

fn bind_root() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("FM_BIND_TEST_ROOT") {
        let root = PathBuf::from(root);
        assert_eq!(
            PathBuf::from(std::env::var_os("XDG_DATA_HOME").unwrap()),
            root.join("data")
        );
        return Some(root);
    }
    let root = std::env::temp_dir().join(format!("fm-bind-{}", Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    let test_name = format!("{module}::bind_mounted_self_targets_are_refused");
    let out = std::process::Command::new("unshare")
        .args(["-rm", "--"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", &test_name, "--nocapture"])
        .env("FM_BIND_TEST_ROOT", &root)
        .env("XDG_DATA_HOME", root.join("data"))
        .output()
        .unwrap();
    fs::remove_dir_all(&root).unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && log.contains("test result: ok. 1 passed"),
        "{log}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    None
}

fn bind_mount(source: &Path, target: &Path) {
    let status = std::process::Command::new("mount")
        .arg("--bind")
        .arg(source)
        .arg(target)
        .status()
        .unwrap();
    assert!(
        status.success(),
        "mount --bind {} {} failed: {status}",
        source.display(),
        target.display()
    );
}

/// Resolving the target is enough to refuse a missing planned output, without starting a
/// transfer that could copy or move a folder into itself without bound.
fn refused_into_itself(kind: TransferKind, src: &Path, dest: &Path) {
    let sources = [src.to_path_buf()];
    let (tx, _events) = unbounded();
    let mut state = WorkerState::new(
        queued_transfer(kind, &sources, dest.to_path_buf()),
        &sources,
        Arc::default(),
        tx,
    );
    let result = resolve_transfer_target(&mut state, kind, src, dest);
    assert!(
        matches!(result, Err(WorkerStop::Failed(err)) if err.contains("into itself")),
        "{kind:?} into {} was not refused as a self-transfer",
        dest.display()
    );
}

#[test]
fn bind_mounted_self_targets_are_refused() {
    let Some(root) = bind_root() else { return };
    fs::create_dir_all(root.join("data")).unwrap();
    let origin = root.join("origin/proj");
    fs::create_dir_all(origin.join("sub")).unwrap();
    let dest = root.join("dest");
    let dest_proj = dest.join("proj");
    fs::create_dir_all(&dest_proj).unwrap();
    fs::write(origin.join("data.txt"), b"bind data").unwrap();
    bind_mount(&origin, &dest_proj);

    // A direct bind of a descendant does not expose the source in its ancestors.
    let descendant = root.join("mounted sub");
    fs::create_dir(&descendant).unwrap();
    bind_mount(&origin.join("sub"), &descendant);
    for dest_dir in [dest_proj.clone(), dest_proj.join("sub"), descendant] {
        assert!(!dest_dir.join("proj").try_exists().unwrap());
        for kind in [TransferKind::Copy, TransferKind::Move] {
            refused_into_itself(kind, &origin, &dest_dir);
        }
    }

    check_bound_merge(&origin, &dest);
    check_bound_file_paste(&root, &origin, &dest_proj);
    for kind in [TransferKind::Copy, TransferKind::Move] {
        check_nested_merge(&root.join(format!("{kind:?}")), kind);
    }
}

fn check_nested_merge(root: &Path, kind: TransferKind) {
    let origin = root.join("origin/proj");
    let dest = root.join("dest");
    let alias = dest.join("proj/sub");
    fs::create_dir_all(origin.join("sub")).unwrap();
    fs::create_dir_all(&alias).unwrap();
    fs::write(origin.join("ok.txt"), b"sibling").unwrap();
    fs::write(origin.join("sub/data.txt"), b"nested").unwrap();
    bind_mount(&origin, &alias);

    let (status, _, prompts) = run_answering(
        kind,
        vec![origin.clone()],
        dest.clone(),
        ConflictResolution::Cancel,
    );
    assert_eq!(prompts, 0, "{kind:?}: {status:?}");
    assert!(
        matches!(&status, TransferStatus::Failed(err) if err.contains("into itself")),
        "{kind:?}: {status:?}"
    );
    assert_eq!(fs::read(origin.join("sub/data.txt")).unwrap(), b"nested");
    assert!(!origin.join("data.txt").try_exists().unwrap());
    assert_eq!(fs::read(dest.join("proj/ok.txt")).unwrap(), b"sibling");
}

fn check_bound_merge(origin: &Path, dest: &Path) {
    for kind in [TransferKind::Copy, TransferKind::Move] {
        let (status, _, prompts) = run_answering(
            kind,
            vec![origin.to_owned()],
            dest.to_owned(),
            ConflictResolution::Cancel,
        );
        assert_eq!(prompts, 0, "{kind:?}: prompt before refusal: {status:?}");
        assert!(
            matches!(&status, TransferStatus::Failed(err) if err.contains("into itself")),
            "{kind:?}: {status:?}"
        );
        assert_eq!(
            fs::read(origin.join("data.txt")).unwrap(),
            b"bind data",
            "{kind:?}"
        );
    }
}

fn check_bound_file_paste(root: &Path, origin: &Path, bound: &Path) {
    let file = origin.join("data.txt");
    for kind in [TransferKind::Move, TransferKind::Copy] {
        let (status, undo, prompts) = run_answering(
            kind,
            vec![file.clone()],
            bound.to_owned(),
            ConflictResolution::Cancel,
        );
        assert_eq!(prompts, 0, "{kind:?}: {status:?}");
        assert_eq!(status, TransferStatus::Completed, "{kind:?}");
        if kind == TransferKind::Move {
            assert!(undo.is_none(), "a move onto itself has no undo");
        }
    }
    assert_eq!(fs::read(&file).unwrap(), b"bind data");
    assert_eq!(fs::read(origin.join("data (2).txt")).unwrap(), b"bind data");
    check_hardlink_control(root, &file);
}

fn check_hardlink_control(root: &Path, source: &Path) {
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    fs::hard_link(source, other.join("data.txt")).unwrap();
    let (status, _, prompts) = run_answering(
        TransferKind::Copy,
        vec![source.to_owned()],
        other.clone(),
        ConflictResolution::Skip,
    );
    assert_eq!(prompts, 1, "{status:?}");
    assert_eq!(status, TransferStatus::Completed);
    assert_eq!(fs::read(other.join("data.txt")).unwrap(), b"bind data");
    assert!(!other.join("data (2).txt").try_exists().unwrap());
}
