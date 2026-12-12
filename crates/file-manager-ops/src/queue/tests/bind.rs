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
    let root = std::env::temp_dir().join(format!("fm-bind-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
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
        .args(["--bind"])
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
    let sources = vec![src.to_path_buf()];
    let (tx, _events) = unbounded();
    let mut state = WorkerState::new(
        queued_transfer(kind, &sources, dest.to_path_buf()),
        &sources,
        Arc::default(),
        tx,
    );
    match resolve_transfer_target(&mut state, kind, src, dest) {
        Err(WorkerStop::Failed(err)) if err.contains("into itself") => {}
        Err(WorkerStop::Failed(err)) => {
            panic!("{kind:?} into {}: wrong refusal: {err}", dest.display())
        }
        Err(WorkerStop::Cancelled) => {
            panic!("{kind:?} into {}: cancelled", dest.display())
        }
        Ok(_) => panic!("{kind:?} into {}: not refused", dest.display()),
    }
}

fn run_bind_scenarios(root: &Path) {
    fs::create_dir_all(root.join("data")).unwrap();
    let origin = root.join("origin/proj");
    fs::create_dir_all(origin.join("sub")).unwrap();
    let dest = root.join("dest");
    let dest_proj = dest.join("proj");
    fs::create_dir_all(&dest_proj).unwrap();
    fs::write(origin.join("data.txt"), b"bind data").unwrap();
    bind_mount(&origin, &dest_proj);

    // The planned output is missing under both the mount itself and a folder inside it.
    for dest_dir in [dest_proj.clone(), dest_proj.join("sub")] {
        assert!(
            !dest_dir.join("proj").exists(),
            "planned output exists under {}",
            dest_dir.display()
        );
        for kind in [TransferKind::Copy, TransferKind::Move] {
            refused_into_itself(kind, &origin, &dest_dir);
        }
    }

    for kind in [TransferKind::Copy, TransferKind::Move] {
        let (status, _, prompts) = run_answering(
            kind,
            vec![origin.clone()],
            dest.clone(),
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

#[test]
fn bind_mounted_self_targets_are_refused() {
    let Some(root) = bind_root() else {
        return;
    };
    run_bind_scenarios(&root);
}
