use super::*;
use futures_channel::mpsc::unbounded;

mod bind;
mod copy_identity;
mod late_files;
mod late_keep_both;
mod moves;
mod overwrites;

#[test]
fn copies_moves_and_resolves_keep_both_conflicts() {
    let root = std::env::temp_dir().join(format!("file_manager_queue_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let src_dir = root.join("src");
    let dst_dir = root.join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    let src_file = src_dir.join("sample.txt");
    fs::write(&src_file, b"payload-12345").unwrap();
    fs::write(dst_dir.join("sample.txt"), b"existing").unwrap();

    let (tx, mut rx) = unbounded();
    let (_id, _ctrl) = spawn_transfer_job(
        TransferKind::Copy,
        vec![src_file.clone()],
        dst_dir.clone(),
        tx,
    );

    let mut finished_ok = false;
    let mut got_conflict = false;
    while let Ok(Some(ev)) = wait_event(&mut rx) {
        match ev {
            TransferEvent::Conflict(mut prompt) => {
                got_conflict = true;
                prompt.respond(ConflictDecision {
                    resolution: ConflictResolution::KeepBoth,
                    apply_to_all: false,
                });
            }
            TransferEvent::Finished { snapshot, .. } => {
                finished_ok = matches!(snapshot.status, TransferStatus::Completed);
                break;
            }
            TransferEvent::Progress(_) => {}
        }
    }

    assert!(got_conflict);
    assert!(finished_ok);
    assert_eq!(fs::read(dst_dir.join("sample.txt")).unwrap(), b"existing");
    assert_eq!(
        fs::read(dst_dir.join("sample (2).txt")).unwrap(),
        b"payload-12345"
    );

    let _ = fs::remove_dir_all(&root);
}

fn run_to_finish(
    kind: TransferKind,
    sources: Vec<PathBuf>,
    dst_dir: PathBuf,
) -> (TransferSnapshot, Option<UndoAction>) {
    let (tx, mut rx) = unbounded();
    spawn_transfer_job(kind, sources, dst_dir, tx);
    while let Ok(Some(ev)) = wait_event(&mut rx) {
        if let TransferEvent::Finished {
            snapshot,
            undo_action,
            ..
        } = ev
        {
            return (snapshot, undo_action);
        }
    }
    panic!("transfer did not finish");
}

#[test]
fn an_item_that_fails_does_not_stop_the_others() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = std::env::temp_dir().join(format!("fm_item_fail_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let src = root.join("src");
    let locked = src.join("locked");
    fs::create_dir_all(locked.join("inner")).unwrap();
    fs::write(src.join("a.txt"), b"a").unwrap();
    fs::write(src.join("b.txt"), b"b").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let dst = root.join("dst");
    fs::create_dir_all(&dst).unwrap();

    let (snapshot, undo) = run_to_finish(
        TransferKind::Copy,
        vec![src.join("a.txt"), locked.clone(), src.join("b.txt")],
        dst.clone(),
    );
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    let copied_a = fs::read(dst.join("a.txt"));
    let copied_b = fs::read(dst.join("b.txt"));
    let _ = fs::remove_dir_all(&root);

    assert_eq!(copied_a.unwrap(), b"a");
    assert_eq!(copied_b.unwrap(), b"b");
    let TransferStatus::Failed(err) = snapshot.status else {
        panic!("expected a failure, got {:?}", snapshot.status);
    };
    let failed_item = format!(
        "1 of 3 items could not be copied: \"{}\": ",
        locked.display()
    );
    assert!(err.starts_with(&failed_item), "{err}");
    assert!(err.contains("locked"), "{err}");
    assert!(undo.is_some(), "the copied files can be undone");
}

/// Inside a folder too: two unreadable files do not stop the copy of the rest of the
/// folder, whatever the order read_dir returns, and both are named.
#[test]
fn an_entry_that_fails_inside_a_folder_does_not_stop_its_siblings() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = std::env::temp_dir().join(format!("fm_child_fail_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let src = root.join("src");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("sub/in.txt"), b"in").unwrap();
    let readable = ["a.txt", "b.txt", "y.txt", "z.txt"];
    for name in readable {
        fs::write(src.join(name), name).unwrap();
    }
    let locked = [src.join("m_locked"), src.join("n_locked")];
    for path in &locked {
        fs::write(path, b"x").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    }
    let dst = root.join("dst");
    fs::create_dir_all(&dst).unwrap();

    let (snapshot, _) = run_to_finish(TransferKind::Copy, vec![src.clone()], dst.clone());
    let copied: Vec<bool> = readable
        .iter()
        .map(|name| dst.join("src").join(name).exists())
        .collect();
    let copied_sub = fs::read(dst.join("src/sub/in.txt"));
    let _ = fs::remove_dir_all(&root);

    assert_eq!(copied, [true; 4]);
    assert_eq!(copied_sub.unwrap(), b"in");
    let TransferStatus::Failed(err) = snapshot.status else {
        panic!("expected a failure, got {:?}", snapshot.status);
    };
    assert!(
        err.contains("m_locked") && err.contains("n_locked"),
        "{err}"
    );
}

fn mkfifo(path: &Path) {
    let status = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn a_copy_keeps_links_as_links_and_leaves_out_fifos() {
    use std::os::unix::fs::symlink;
    let root =
        std::env::temp_dir().join(format!("file_manager_queue_special_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(src.join("a.txt"), b"a").unwrap();
    symlink("a.txt", src.join("file-link")).unwrap();
    symlink(&root, src.join("folder-link")).unwrap();
    mkfifo(&src.join("sub/pipe"));

    let (tx, mut rx) = unbounded();
    spawn_transfer_job(TransferKind::Copy, vec![src.clone()], dst.clone(), tx);
    let (snapshot, left_out) = loop {
        match wait_event(&mut rx) {
            Ok(Some(TransferEvent::Finished {
                snapshot, left_out, ..
            })) => break (snapshot, left_out),
            Ok(Some(_)) => {}
            other => panic!("transfer did not finish: {:?}", other.is_ok()),
        }
    };

    assert_eq!(snapshot.status, TransferStatus::Completed);
    let copy = dst.join("src");
    assert_eq!(
        fs::read_link(copy.join("file-link")).unwrap(),
        Path::new("a.txt")
    );
    assert_eq!(fs::read_link(copy.join("folder-link")).unwrap(), root);
    assert!(copy.join("sub").is_dir());
    assert!(fs::symlink_metadata(copy.join("sub/pipe")).is_err());
    assert_eq!(left_out.special, vec![src.join("sub/pipe")]);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_folder_and_a_file_with_the_same_name_are_left_as_they_are() {
    let root =
        std::env::temp_dir().join(format!("file_manager_queue_clash_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(src.join("x")).unwrap();
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::create_dir_all(dst.join("sub/z")).unwrap();
    fs::write(src.join("x/inner.txt"), b"in").unwrap();
    fs::write(src.join("sub/z"), b"file z").unwrap();
    fs::write(src.join("sub/w"), b"w").unwrap();
    fs::write(src.join("y"), b"y").unwrap();
    fs::write(dst.join("x"), b"file x").unwrap();
    fs::write(dst.join("sub/z/keep.txt"), b"keep").unwrap();

    let (tx, mut rx) = unbounded();
    let sources = vec![src.join("x"), src.join("sub"), src.join("y")];
    spawn_transfer_job(TransferKind::Move, sources, dst.clone(), tx);
    let (snapshot, left_out) = loop {
        match wait_event(&mut rx) {
            Ok(Some(TransferEvent::Finished {
                snapshot, left_out, ..
            })) => break (snapshot, left_out),
            Ok(Some(_)) => {}
            other => panic!("transfer did not finish: {:?}", other.is_ok()),
        }
    };

    assert_eq!(snapshot.status, TransferStatus::Completed);
    assert_eq!(
        left_out.type_clashes,
        vec![dst.join("x"), dst.join("sub/z")]
    );
    assert_eq!(fs::read(dst.join("x")).unwrap(), b"file x");
    assert_eq!(fs::read(dst.join("sub/z/keep.txt")).unwrap(), b"keep");
    assert_eq!(fs::read(dst.join("sub/w")).unwrap(), b"w");
    assert_eq!(fs::read(dst.join("y")).unwrap(), b"y");
    assert!(src.join("x/inner.txt").exists() && src.join("sub/z").exists());
    assert_eq!(snapshot.files_done, snapshot.files_total);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_folder_is_not_merged_into_itself_through_a_link_at_the_target() {
    let root = std::env::temp_dir().join(format!("file_manager_queue_loop_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("a/proj")).unwrap();
    fs::create_dir_all(root.join("b")).unwrap();
    fs::write(root.join("a/proj/data.txt"), b"keep me").unwrap();
    std::os::unix::fs::symlink(root.join("a/proj"), root.join("b/proj")).unwrap();

    let (tx, mut rx) = unbounded();
    spawn_transfer_job(
        TransferKind::Copy,
        vec![root.join("a/proj")],
        root.join("b"),
        tx,
    );
    let status = loop {
        match wait_event(&mut rx) {
            Ok(Some(TransferEvent::Finished { snapshot, .. })) => break snapshot.status,
            Ok(Some(_)) => {}
            other => panic!("transfer did not finish: {:?}", other.is_ok()),
        }
    };
    let data = fs::read(root.join("a/proj/data.txt")).unwrap();
    fs::remove_dir_all(&root).unwrap();
    assert!(
        matches!(status, TransferStatus::Failed(ref e) if e.contains("into itself")),
        "{status:?}"
    );
    assert_eq!(data, b"keep me");
}

/// Runs a job to its end, answering every conflict prompt with `answer`; returns the end
/// status, the undo entry and how many prompts came.
fn run_answering(
    kind: TransferKind,
    sources: Vec<PathBuf>,
    dst_dir: PathBuf,
    answer: ConflictResolution,
) -> (TransferStatus, Option<UndoAction>, usize) {
    run_with_conflicts(kind, sources, dst_dir, || answer)
}

fn run_with_conflicts(
    kind: TransferKind,
    sources: Vec<PathBuf>,
    dst_dir: PathBuf,
    mut answer: impl FnMut() -> ConflictResolution,
) -> (TransferStatus, Option<UndoAction>, usize) {
    let (tx, mut rx) = unbounded();
    spawn_transfer_job(kind, sources, dst_dir, tx);
    let mut prompts = 0;
    loop {
        match wait_event(&mut rx) {
            Ok(Some(TransferEvent::Conflict(mut prompt))) => {
                prompts += 1;
                prompt.respond(ConflictDecision {
                    resolution: answer(),
                    apply_to_all: false,
                });
            }
            Ok(Some(TransferEvent::Finished {
                snapshot,
                undo_action,
                ..
            })) => return (snapshot.status, undo_action, prompts),
            Ok(Some(TransferEvent::Progress(_))) => {}
            other => panic!("transfer did not finish: {:?}", other.is_ok()),
        }
    }
}

#[test]
fn failed_transfers_distinguish_locked_missing_and_nonfolder_destinations() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("fm_dest_{}", std::process::id()));
    let locked = root.join("locked");
    let folder = locked.join("folder");
    fs::create_dir_all(&folder).unwrap();
    let source = root.join("source");
    let file = root.join("file");
    fs::write(&source, b"original").unwrap();
    fs::write(&file, b"untouched").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o400)).unwrap();
    let cases = [
        (&folder, "Permission denied"),
        (&root.join("missing"), "does not exist"),
        (&file, "not a folder"),
    ];
    let results = cases.map(|(path, _)| {
        run_answering(
            TransferKind::Move,
            vec![source.clone()],
            path.clone(),
            ConflictResolution::Skip,
        )
    });
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(fs::read(source).unwrap(), b"original");
    assert_eq!(fs::read(&file).unwrap(), b"untouched");
    assert!(fs::read_dir(&folder).unwrap().next().is_none());
    fs::remove_dir_all(root).unwrap();
    for ((path, reason), result) in cases.into_iter().zip(results) {
        assert_destination_error(path, reason, result);
    }
}

fn assert_destination_error(
    path: &Path,
    reason: &str,
    result: (TransferStatus, Option<UndoAction>, usize),
) {
    let (TransferStatus::Failed(err), None, 0) = result else {
        panic!("{result:?}")
    };
    assert!(
        err.contains(reason) && err.contains(&path.display().to_string()),
        "{err}"
    );
}

/// A file moved or copied into its own folder reached through a link is the same entry: no
/// Overwrite prompt; a move does nothing, a copy keeps both.
#[test]
fn a_file_onto_itself_through_a_linked_folder_is_not_a_clash() {
    let root = std::env::temp_dir().join(format!(
        "file_manager_queue_self_via_link_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("real/proj")).unwrap();
    let file = root.join("real/proj/file.txt");
    fs::write(&file, b"mine").unwrap();
    std::os::unix::fs::symlink(root.join("real/proj"), root.join("alias")).unwrap();

    let answer = ConflictResolution::Overwrite;
    let moved = run_answering(
        TransferKind::Move,
        vec![file.clone()],
        root.join("alias"),
        answer,
    );
    let copied = run_answering(
        TransferKind::Copy,
        vec![file.clone()],
        root.join("alias"),
        answer,
    );
    let names = {
        let mut names: Vec<String> = fs::read_dir(root.join("real/proj"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let content = fs::read(&file).unwrap();
    fs::remove_dir_all(&root).unwrap();

    assert_eq!((moved.2, copied.2), (0, 0), "no prompt");
    assert!(
        matches!(moved.0, TransferStatus::Completed),
        "{:?}",
        moved.0
    );
    assert!(moved.1.is_none(), "a move that did nothing has no undo");
    assert!(
        matches!(copied.0, TransferStatus::Completed),
        "{:?}",
        copied.0
    );
    assert_eq!(names, ["file (2).txt", "file.txt"]);
    assert_eq!(content, b"mine");
}

/// A folder inside a merge whose target is a link back into the source is refused, as at
/// the top level, before a file is offered to overwrite itself.
#[test]
fn a_nested_folder_is_not_merged_into_itself_through_a_link() {
    let root = std::env::temp_dir().join(format!(
        "file_manager_queue_merge_loop_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src/proj/sub/inner")).unwrap();
    fs::create_dir_all(root.join("dst/proj")).unwrap();
    let data = root.join("src/proj/sub/inner/x.txt");
    fs::write(&data, b"keep me").unwrap();
    std::os::unix::fs::symlink(root.join("src/proj/sub"), root.join("dst/proj/sub")).unwrap();

    for kind in [TransferKind::Copy, TransferKind::Move] {
        let (status, _, prompts) = run_answering(
            kind,
            vec![root.join("src/proj")],
            root.join("dst"),
            ConflictResolution::Overwrite,
        );
        let kept = fs::read(&data);
        assert!(
            matches!(status, TransferStatus::Failed(ref e) if e.contains("into itself")),
            "{kind:?}: {status:?}"
        );
        assert_eq!(prompts, 0, "{kind:?}");
        assert_eq!(kept.unwrap(), b"keep me", "{kind:?}");
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_file_with_the_longest_allowed_name_is_copied() {
    let root = std::env::temp_dir().join(format!("file_manager_queue_long_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    let name = "n".repeat(255);
    fs::write(src.join(&name), b"long").unwrap();

    let (snapshot, _) = run_to_finish(TransferKind::Copy, vec![src.join(&name)], dst.clone());

    assert_eq!(snapshot.status, TransferStatus::Completed);
    assert_eq!(fs::read(dst.join(&name)).unwrap(), b"long");
    fs::remove_dir_all(&root).unwrap();
}

/// A file selected through a linked folder (`alias/proj/f.txt`, `alias` leading to `real`)
/// is inside the selected `real/proj`: copied once, with its folder.
#[test]
fn a_source_inside_another_source_through_a_link_is_copied_once() {
    let root =
        std::env::temp_dir().join(format!("file_manager_queue_alias_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("real/proj")).unwrap();
    fs::create_dir_all(root.join("dst")).unwrap();
    fs::write(root.join("real/proj/f.txt"), b"f").unwrap();
    std::os::unix::fs::symlink(root.join("real"), root.join("alias")).unwrap();

    let sources = vec![root.join("real/proj"), root.join("alias/proj/f.txt")];
    let (snapshot, undo) = run_to_finish(TransferKind::Copy, sources, root.join("dst"));
    let mut names: Vec<String> = fs::read_dir(root.join("dst"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(snapshot.status, TransferStatus::Completed);
    assert_eq!(names, ["proj"]);
    assert!(
        matches!(&undo, Some(UndoAction::Copy { created, .. }) if created.len() == 1),
        "{undo:?}"
    );
}

#[test]
fn copying_a_folder_into_itself_through_a_link_is_refused_before_writing() {
    use std::os::unix::fs::symlink;
    let root = std::env::temp_dir().join(format!("file_manager_queue_self_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("proj/sub")).unwrap();
    fs::write(root.join("proj/file.txt"), b"x").unwrap();
    symlink(root.join("proj"), root.join("alias")).unwrap();

    let (snapshot, _) = run_to_finish(
        TransferKind::Copy,
        vec![root.join("proj")],
        root.join("alias/sub"),
    );
    let left = fs::read_dir(root.join("proj/sub")).unwrap().count();
    let _ = fs::remove_dir_all(&root);
    let TransferStatus::Failed(err) = snapshot.status else {
        panic!("expected a failure, got {:?}", snapshot.status);
    };
    assert!(err.contains("into itself"), "{err}");
    assert_eq!(left, 0);
}

#[test]
fn a_missing_source_is_left_out_and_the_others_go_on() {
    let root =
        std::env::temp_dir().join(format!("file_manager_queue_missing_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(src.join("here.txt"), b"x").unwrap();

    let (tx, mut rx) = unbounded();
    spawn_transfer_job(
        TransferKind::Copy,
        vec![src.join("gone.txt"), src.join("here.txt")],
        dst.clone(),
        tx,
    );
    let mut finished = None;
    while let Ok(Some(ev)) = wait_event(&mut rx) {
        if let TransferEvent::Finished {
            snapshot, left_out, ..
        } = ev
        {
            finished = Some((snapshot.status, left_out.missing));
            break;
        }
    }
    let copied = dst.join("here.txt").exists();
    let _ = fs::remove_dir_all(&root);
    assert_eq!(
        finished,
        Some((TransferStatus::Completed, vec![src.join("gone.txt")]))
    );
    assert!(copied);
}

#[test]
fn a_copied_file_keeps_its_permission_bits() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("file_manager_queue_mode_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(src.join("run.sh"), b"#!/bin/sh\n").unwrap();
    fs::set_permissions(src.join("run.sh"), fs::Permissions::from_mode(0o750)).unwrap();

    let (snapshot, _) = run_to_finish(TransferKind::Copy, vec![src.join("run.sh")], dst.clone());
    let mode = fs::metadata(dst.join("run.sh"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    let leftovers: Vec<_> = fs::read_dir(&dst)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    let _ = fs::remove_dir_all(&root);
    assert_eq!(snapshot.status, TransferStatus::Completed);
    assert_eq!(mode, 0o750);
    assert_eq!(leftovers, ["run.sh"]);
    assert!(snapshot.permissions_not_kept.is_empty());
    assert_eq!(snapshot.permissions_not_kept_summary(), None);
}

#[test]
fn a_drive_that_rejects_permissions_is_named_in_the_finished_row() {
    // The seam: a fabricated refused set_permissions (EPERM/EOPNOTSUPP/EINVAL on a
    // vfat/exfat/FUSE drive; no mkfs.vfat here for a real image) is recorded, and the
    // finished-row summary names the count and one example. Other errors fail the file.
    let drive = Path::new("/mnt/usb/secret.txt");
    let mut not_kept: Vec<PathBuf> = Vec::new();
    super::copy::record_permission_result(&mut not_kept, drive, Ok(())).unwrap();
    assert!(
        not_kept.is_empty(),
        "a drive that accepts permissions warns about nothing"
    );
    for code in [1, 95, 22] {
        let err = std::io::Error::from_raw_os_error(code);
        super::copy::record_permission_result(&mut not_kept, drive, Err(err)).unwrap();
    }
    assert_eq!(
        not_kept,
        vec![
            drive.to_path_buf(),
            drive.to_path_buf(),
            drive.to_path_buf()
        ]
    );
    let mut other: Vec<PathBuf> = Vec::new();
    for code in [13, 28] {
        let err = std::io::Error::from_raw_os_error(code);
        let failed = super::copy::record_permission_result(&mut other, drive, Err(err));
        assert!(
            matches!(failed, Err(WorkerStop::Failed(_))),
            "errno {code} fails the file"
        );
    }
    assert!(other.is_empty());
    // A real copy on a drive that accepts permissions records nothing (no false warning).
    let root = std::env::temp_dir().join(format!(
        "file_manager_queue_permwarn_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(src.join("secret.txt"), b"hidden").unwrap();
    let (snapshot, _) = run_to_finish(
        TransferKind::Copy,
        vec![src.join("secret.txt")],
        dst.clone(),
    );
    let copied = fs::read(dst.join("secret.txt"));
    let _ = fs::remove_dir_all(&root);
    assert_eq!(snapshot.status, TransferStatus::Completed);
    assert_eq!(copied.unwrap(), b"hidden");
    assert!(snapshot.permissions_not_kept.is_empty());
    assert_eq!(snapshot.permissions_not_kept_summary(), None);
    // The finished-row wording (count + one example), and no warning while running.
    let mut finished = snapshot.clone();
    finished.permissions_not_kept = vec![PathBuf::from("/mnt/usb/a.txt")];
    finished.status = TransferStatus::Completed;
    assert_eq!(
        finished.permissions_not_kept_summary().as_deref(),
        Some("Permissions could not be kept for 1 item: \"a.txt\"")
    );
    finished.permissions_not_kept = vec![
        PathBuf::from("/mnt/usb/a.txt"),
        PathBuf::from("/mnt/usb/b.txt"),
    ];
    assert_eq!(
        finished.permissions_not_kept_summary().as_deref(),
        Some("Permissions could not be kept for 2 items: \"a.txt\"")
    );
    finished.status = TransferStatus::Running;
    assert_eq!(finished.permissions_not_kept_summary(), None);
}

fn refused_paths() -> Vec<PathBuf> {
    // Fabricated refused paths (no vfat drive needed); order and the duplicate
    // entry must survive to the Finished snapshot unchanged.
    vec![
        PathBuf::from("/mnt/usb/secret.txt"),
        PathBuf::from("/mnt/usb/secret.txt"),
        PathBuf::from("/mnt/usb/other.txt"),
    ]
}

fn seeded_worker() -> (
    WorkerState,
    futures_channel::mpsc::UnboundedReceiver<TransferEvent>,
    Arc<TransferControl>,
) {
    let (tx, rx) = unbounded();
    let control = Arc::new(TransferControl::new());
    let queued = queued_transfer(
        TransferKind::Copy,
        &[PathBuf::from("/src/a.txt")],
        PathBuf::from("/mnt/usb"),
    );
    let mut state = WorkerState::new(queued, &[PathBuf::from("/src/a.txt")], control.clone(), tx);
    state.permissions_not_kept = refused_paths();
    (state, rx, control)
}

fn next_progress(
    rx: &mut futures_channel::mpsc::UnboundedReceiver<TransferEvent>,
) -> TransferSnapshot {
    match wait_event(rx) {
        Ok(Some(TransferEvent::Progress(snapshot))) => snapshot,
        Ok(Some(_)) => panic!("expected a Progress event"),
        other => panic!("expected a Progress event, got {}", other.is_ok()),
    }
}

fn next_finished(
    rx: &mut futures_channel::mpsc::UnboundedReceiver<TransferEvent>,
) -> TransferSnapshot {
    match wait_event(rx) {
        Ok(Some(TransferEvent::Finished { snapshot, .. })) => snapshot,
        Ok(Some(_)) => panic!("expected a Finished event"),
        other => panic!("expected a Finished event, got {}", other.is_ok()),
    }
}

#[test]
fn progress_never_carries_permissions_not_kept_but_the_finished_event_does() {
    // Running, on the real worker channel.
    let (mut state, mut rx, _control) = seeded_worker();
    state.emit_progress(TransferStatus::Running, true);
    let running = next_progress(&mut rx);
    assert_eq!(running.status, TransferStatus::Running);
    assert!(running.permissions_not_kept.is_empty());
    assert_eq!(running.permissions_not_kept_summary(), None);
    // Terminal success moves the accumulated paths, in order with the duplicate.
    state.finish(Ok(()), None);
    let finished = next_finished(&mut rx);
    assert_eq!(finished.status, TransferStatus::Completed);
    assert_eq!(finished.permissions_not_kept, refused_paths());
    assert_eq!(
        finished.permissions_not_kept_summary().as_deref(),
        Some("Permissions could not be kept for 3 items: \"secret.txt\"")
    );
}

#[test]
fn paused_progress_never_carries_permissions_not_kept() {
    let (mut state, mut rx, control) = seeded_worker();
    control.toggle_pause();
    let worker = std::thread::spawn(move || {
        let result = state.check_pause_or_cancel();
        (state, result.map_err(|stop| format!("{stop:?}")))
    });
    let paused = next_progress(&mut rx);
    assert_eq!(paused.status, TransferStatus::Paused);
    assert!(paused.permissions_not_kept.is_empty());
    assert_eq!(paused.permissions_not_kept_summary(), None);
    // Resume (toggle back); the worker resumes and its Running progress is empty too.
    control.toggle_pause();
    let running = next_progress(&mut rx);
    assert_eq!(running.status, TransferStatus::Running);
    assert!(running.permissions_not_kept.is_empty());
    let (state, result) = worker.join().unwrap();
    assert!(result.is_ok());
    assert_eq!(state.permissions_not_kept, refused_paths());
}

#[test]
fn waiting_conflict_progress_never_carries_permissions_not_kept() {
    let (mut state, mut rx, _control) = seeded_worker();
    let worker = std::thread::spawn(move || {
        let result = state.resolve_conflict(
            Path::new("/src/a.txt"),
            Path::new("/mnt/usb/a.txt"),
            false,
        );
        (state, result.map_err(|stop| format!("{stop:?}")))
    });
    let waiting = next_progress(&mut rx);
    assert_eq!(waiting.status, TransferStatus::WaitingConflict);
    assert!(waiting.permissions_not_kept.is_empty());
    assert_eq!(waiting.permissions_not_kept_summary(), None);
    // The Conflict prompt follows; answer Skip so the job ends normally.
    match wait_event(&mut rx) {
        Ok(Some(TransferEvent::Conflict(mut prompt))) => {
            prompt.respond(ConflictDecision {
                resolution: ConflictResolution::Skip,
                apply_to_all: false,
            });
        }
        other => panic!("expected a Conflict event, got {}", other.is_ok()),
    }
    let running = next_progress(&mut rx);
    assert_eq!(running.status, TransferStatus::Running);
    assert!(running.permissions_not_kept.is_empty());
    let (state, result) = worker.join().unwrap();
    assert!(result.is_ok());
    assert_eq!(state.permissions_not_kept, refused_paths());
}

#[test]
fn finished_carries_permissions_not_kept_on_cancel_and_failure_too() {
    // Cancelled.
    let (state, mut rx, _control) = seeded_worker();
    state.finish(Err(WorkerStop::Cancelled), None);
    let cancelled = next_finished(&mut rx);
    assert_eq!(cancelled.status, TransferStatus::Cancelled);
    assert_eq!(cancelled.permissions_not_kept, refused_paths());
    // Failed.
    let (state, mut rx, _control) = seeded_worker();
    state.finish(
        Err(WorkerStop::Failed("boom".to_string())),
        None,
    );
    let failed = next_finished(&mut rx);
    assert_eq!(failed.status, TransferStatus::Failed("boom".to_string()));
    assert_eq!(failed.permissions_not_kept, refused_paths());
}

#[test]
fn a_finished_job_reports_all_of_its_work_done() {
    let root = std::env::temp_dir().join(format!(
        "file_manager_queue_progress_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(src.join("empty")).unwrap();
    fs::create_dir_all(&dst).unwrap();

    let (snapshot, _) = run_to_finish(TransferKind::Copy, vec![src.join("empty")], dst);
    let _ = fs::remove_dir_all(&root);
    assert_eq!(snapshot.status, TransferStatus::Completed);
    assert_eq!(snapshot.files_done, snapshot.files_total);
    assert_eq!(snapshot.fraction(), 1.0);
}

fn wait_event(
    rx: &mut futures_channel::mpsc::UnboundedReceiver<TransferEvent>,
) -> Result<Option<TransferEvent>, ()> {
    for _ in 0..200 {
        if let Ok(ev) = rx.try_recv() {
            return Ok(Some(ev));
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    Err(())
}
