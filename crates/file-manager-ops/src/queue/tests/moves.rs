//! Moves, merges, pause and cancel, and their undo.

use super::*;

/// A move to another filesystem (here `/dev/shm`, a tmpfs) moves what it can of a folder
/// that holds a FIFO: the FIFO and its folder stay, and undo brings back what moved.
#[test]
fn a_move_across_filesystems_records_what_moved_when_a_fifo_stays() {
    let root = std::env::temp_dir().join(format!("file_manager_queue_xdev_{}", std::process::id()));
    let dst = Path::new("/dev/shm").join(format!("file_manager_queue_xdev_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&dst);
    let src = root.join("tree");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::create_dir_all(src.join("whole")).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(src.join("data.txt"), b"d").unwrap();
    fs::write(src.join("whole/f.txt"), b"f").unwrap();
    mkfifo(&src.join("sub/pipe"));

    let (tx, mut rx) = unbounded();
    spawn_transfer_job(TransferKind::Move, vec![src.clone()], dst.clone(), tx);
    let (snapshot, undo, left_out) = loop {
        match wait_event(&mut rx) {
            Ok(Some(TransferEvent::Finished {
                snapshot,
                undo_action,
                left_out,
            })) => break (snapshot, undo_action, left_out),
            Ok(Some(_)) => {}
            other => panic!("transfer did not finish: {:?}", other.is_ok()),
        }
    };
    let moved = dst.join("tree");
    let after_move = (
        fs::read(moved.join("data.txt")).ok(),
        fs::read(moved.join("whole/f.txt")).ok(),
        moved.join("sub").exists(),
        src.join("data.txt").exists() || src.join("whole").exists(),
    );
    let undone = undo.clone().map(|action| {
        let mut history = crate::UndoHistory::default();
        history.push(action);
        history.undo()
    });
    let after_undo = (
        fs::read(src.join("data.txt")).ok(),
        fs::read(src.join("whole/f.txt")).ok(),
    );
    let _ = fs::remove_dir_all(&dst);
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(snapshot.status, TransferStatus::Completed);
    assert_eq!(left_out.special, vec![src.join("sub/pipe")]);
    assert_eq!(
        after_move,
        (Some(b"d".to_vec()), Some(b"f".to_vec()), false, false),
        "moved: data.txt and whole/; no empty sub/ at the destination"
    );
    assert!(matches!(undone, Some(Ok(_))), "{undo:?}");
    assert_eq!(after_undo, (Some(b"d".to_vec()), Some(b"f".to_vec())));
}

#[test]
fn a_source_inside_another_source_moves_once_with_its_folder() {
    let root =
        std::env::temp_dir().join(format!("file_manager_queue_nested_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(src.join("folder")).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(src.join("folder/inner.txt"), b"in").unwrap();
    fs::write(src.join("after.txt"), b"after").unwrap();

    let sources = vec![
        src.join("folder"),
        src.join("folder/inner.txt"),
        src.join("after.txt"),
        src.join("after.txt"),
    ];
    let (snapshot, _) = run_to_finish(TransferKind::Move, sources, dst.clone());

    assert_eq!(snapshot.status, TransferStatus::Completed);
    assert_eq!(fs::read(dst.join("folder/inner.txt")).unwrap(), b"in");
    assert_eq!(fs::read(dst.join("after.txt")).unwrap(), b"after");
    assert!(!dst.join("inner.txt").exists());
    assert_eq!(fs::read_dir(&src).unwrap().count(), 0);
    fs::remove_dir_all(&root).unwrap();
}

/// The report: a move into an existing folder deleted the source file the user chose to
/// skip.
#[test]
fn a_move_merge_leaves_skipped_files_in_the_source() {
    let root = std::env::temp_dir().join(format!("file_manager_queue_skip_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(src.join("folder")).unwrap();
    fs::create_dir_all(dst.join("folder")).unwrap();
    fs::write(src.join("folder/report.txt"), b"new report").unwrap();
    fs::write(src.join("folder/other.txt"), b"other").unwrap();
    fs::write(dst.join("folder/report.txt"), b"old report").unwrap();

    let (tx, mut rx) = unbounded();
    spawn_transfer_job(
        TransferKind::Move,
        vec![src.join("folder")],
        dst.clone(),
        tx,
    );
    let mut finished = None;
    while let Ok(Some(ev)) = wait_event(&mut rx) {
        match ev {
            TransferEvent::Conflict(mut prompt) => prompt.respond(ConflictDecision {
                resolution: ConflictResolution::Skip,
                apply_to_all: false,
            }),
            TransferEvent::Finished {
                snapshot,
                undo_action,
                ..
            } => {
                finished = Some((snapshot.status, undo_action));
                break;
            }
            TransferEvent::Progress(_) => {}
        }
    }
    let contents = |p: PathBuf| fs::read(p).ok();
    let result = (
        contents(src.join("folder/report.txt")),
        contents(dst.join("folder/report.txt")),
        contents(dst.join("folder/other.txt")),
        src.join("folder/other.txt").exists(),
    );
    let _ = fs::remove_dir_all(&root);
    assert_eq!(
        finished,
        Some((
            TransferStatus::Completed,
            Some(UndoAction::Move {
                pairs: vec![(src.join("folder/other.txt"), dst.join("folder/other.txt"))],
                replaced: vec![],
                merged_folders: Vec::new(),
            })
        ))
    );
    assert_eq!(
        result,
        (
            Some(b"new report".to_vec()),
            Some(b"old report".to_vec()),
            Some(b"other".to_vec()),
            false
        )
    );
}

#[test]
fn pause_holds_a_move_merge_part_way_and_cancel_ends_it() {
    let root =
        std::env::temp_dir().join(format!("file_manager_queue_mpause_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(src.join("folder")).unwrap();
    fs::create_dir_all(dst.join("folder")).unwrap();
    for i in 0..20 {
        fs::write(src.join(format!("folder/{i}.txt")), b"x").unwrap();
    }
    // The first item the merge reaches clashes; Pause is pressed while it asks.
    let first = fs::read_dir(src.join("folder"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    fs::write(dst.join("folder").join(&first), b"old").unwrap();

    let (tx, mut rx) = unbounded();
    let (_, control) = spawn_transfer_job(
        TransferKind::Move,
        vec![src.join("folder")],
        dst.clone(),
        tx,
    );
    let mut left_while_paused = None;
    let mut status = None;
    while let Ok(Some(ev)) = wait_event(&mut rx) {
        match ev {
            TransferEvent::Conflict(mut prompt) => {
                control.toggle_pause();
                prompt.respond(ConflictDecision {
                    resolution: ConflictResolution::Skip,
                    apply_to_all: false,
                });
                std::thread::sleep(std::time::Duration::from_millis(300));
                left_while_paused = Some(fs::read_dir(src.join("folder")).unwrap().count());
                control.cancel();
            }
            TransferEvent::Finished { snapshot, .. } => {
                status = Some(snapshot.status);
                break;
            }
            TransferEvent::Progress(_) => {}
        }
    }
    let _ = fs::remove_dir_all(&root);
    assert_eq!(left_while_paused, Some(20), "nothing moved while paused");
    assert_eq!(status, Some(TransferStatus::Cancelled));
}

#[test]
fn a_cancelled_copy_can_still_undo_the_items_it_finished() {
    let root =
        std::env::temp_dir().join(format!("file_manager_queue_cancel_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(src.join("a.txt"), b"a").unwrap();
    fs::write(src.join("b.txt"), b"b").unwrap();
    fs::write(dst.join("b.txt"), b"old b").unwrap();

    let (tx, mut rx) = unbounded();
    spawn_transfer_job(
        TransferKind::Copy,
        vec![src.join("a.txt"), src.join("b.txt")],
        dst.clone(),
        tx,
    );
    let mut finished = None;
    while let Ok(Some(ev)) = wait_event(&mut rx) {
        match ev {
            TransferEvent::Conflict(mut prompt) => prompt.respond(ConflictDecision {
                resolution: ConflictResolution::Cancel,
                apply_to_all: false,
            }),
            TransferEvent::Finished {
                snapshot,
                undo_action,
                ..
            } => {
                finished = Some((snapshot.status, undo_action));
                break;
            }
            TransferEvent::Progress(_) => {}
        }
    }
    let created = crate::CopiedItem::record(&dst.join("a.txt")).unwrap();
    let _ = fs::remove_dir_all(&root);
    assert_eq!(
        finished,
        Some((
            TransferStatus::Cancelled,
            Some(UndoAction::Copy {
                created: vec![created],
                replaced: vec![],
                trashed_copies: vec![],
            })
        ))
    );
}

/// The report: undoing a copy or move into an existing folder removed the files that were
/// already in that folder.
#[test]
fn undo_after_merging_into_an_existing_folder_keeps_what_was_there() {
    let root =
        std::env::temp_dir().join(format!("file_manager_queue_merge_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(src.join("folder/sub")).unwrap();
    fs::create_dir_all(dst.join("folder")).unwrap();
    fs::write(src.join("folder/new.txt"), b"new").unwrap();
    fs::write(src.join("folder/sub/deep.txt"), b"deep").unwrap();
    fs::write(dst.join("folder/old.txt"), b"old").unwrap();

    let (snapshot, copy_undo) =
        run_to_finish(TransferKind::Copy, vec![src.join("folder")], dst.clone());
    assert_eq!(snapshot.status, TransferStatus::Completed);
    let Some(UndoAction::Copy { mut created, .. }) = copy_undo else {
        panic!("copy undo expected");
    };
    created.sort_by(|a, b| a.path.cmp(&b.path));
    let expected: Vec<_> = [dst.join("folder/new.txt"), dst.join("folder/sub")]
        .iter()
        .map(|path| crate::CopiedItem::record(path).unwrap())
        .collect();
    assert_eq!(created, expected);

    fs::remove_dir_all(&dst).unwrap();
    fs::create_dir_all(dst.join("folder")).unwrap();
    fs::write(dst.join("folder/old.txt"), b"old").unwrap();
    let (snapshot, move_undo) =
        run_to_finish(TransferKind::Move, vec![src.join("folder")], dst.clone());
    assert_eq!(snapshot.status, TransferStatus::Completed);
    let mut history = crate::undo::UndoHistory::default();
    history.push(move_undo.expect("move undo"));
    history.undo().unwrap();

    assert_eq!(fs::read(dst.join("folder/old.txt")).unwrap(), b"old");
    assert!(!dst.join("folder/new.txt").exists());
    assert_eq!(fs::read(src.join("folder/new.txt")).unwrap(), b"new");
    assert_eq!(fs::read(src.join("folder/sub/deep.txt")).unwrap(), b"deep");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn move_renames_into_place_and_records_undo_pairs() {
    let root = std::env::temp_dir().join(format!("file_manager_queue_move_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let src_dir = root.join("src");
    let dst_dir = root.join("dst");
    fs::create_dir_all(src_dir.join("folder")).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();
    fs::write(src_dir.join("folder/inner.txt"), b"inner").unwrap();
    fs::write(src_dir.join("a.txt"), b"alpha").unwrap();

    let sources = vec![src_dir.join("a.txt"), src_dir.join("folder")];
    let (tx, mut rx) = unbounded();
    spawn_transfer_job(TransferKind::Move, sources.clone(), dst_dir.clone(), tx);

    let mut finished = None;
    while let Ok(Some(ev)) = wait_event(&mut rx) {
        if let TransferEvent::Finished {
            snapshot,
            undo_action,
            ..
        } = ev
        {
            finished = Some((snapshot, undo_action));
            break;
        }
    }
    let (snapshot, undo_action) = finished.expect("transfer finished");

    assert!(matches!(snapshot.status, TransferStatus::Completed));
    assert_eq!(snapshot.files_done, 2);
    assert!(!sources[0].exists() && !sources[1].exists());
    assert_eq!(fs::read(dst_dir.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(
        fs::read(dst_dir.join("folder/inner.txt")).unwrap(),
        b"inner"
    );
    match undo_action {
        Some(UndoAction::Move { pairs, .. }) => assert_eq!(
            pairs,
            vec![
                (sources[0].clone(), dst_dir.join("a.txt")),
                (sources[1].clone(), dst_dir.join("folder")),
            ]
        ),
        other => panic!("expected a Move undo action, got {other:?}"),
    }

    let _ = fs::remove_dir_all(&root);
}

/// Cancelling a copy mid-file ends the job cancelled and leaves no `.part` behind: the
/// destination folder holds neither the target nor the partial copy.
#[test]
fn cancelling_a_copy_mid_file_removes_its_part_file() {
    let root = std::env::temp_dir().join(format!("file_manager_queue_part_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    // Large enough that the copy is still streaming when the cancel lands.
    fs::write(src.join("big.bin"), vec![7u8; 128 * 1024 * 1024]).unwrap();

    let (tx, mut rx) = unbounded();
    let (_, control) = spawn_transfer_job(
        TransferKind::Copy,
        vec![src.join("big.bin")],
        dst.clone(),
        tx,
    );
    // Wait until the worker has created its `.part` file, then cancel.
    let mut saw_part = false;
    for _ in 0..200 {
        let names: Vec<String> = fs::read_dir(&dst)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        if names.iter().any(|n| n.ends_with(".part")) {
            saw_part = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    control.cancel();
    let mut status = None;
    while let Ok(Some(ev)) = wait_event(&mut rx) {
        if let TransferEvent::Finished { snapshot, .. } = ev {
            status = Some(snapshot.status);
            break;
        }
    }
    let left_in_dst: Vec<String> = fs::read_dir(&dst)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let _ = fs::remove_dir_all(&root);
    assert!(
        saw_part,
        "the copy created its .part file before the cancel"
    );
    assert_eq!(status, Some(TransferStatus::Cancelled));
    assert_eq!(
        left_in_dst,
        Vec::<String>::new(),
        "no target and no .part file remain"
    );
}

/// Moving a folder without files onto one of the same name removed it with nothing to undo.
#[test]
fn undo_of_a_merge_makes_empty_source_folders_again() {
    let root = std::env::temp_dir().join(format!("file_manager_empty_{}", Uuid::new_v4()));
    let (src, dst) = (root.join("src/Photos"), root.join("dst/Photos"));
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::create_dir_all(dst.join("sub")).unwrap();
    fs::write(dst.join("old.txt"), b"old").unwrap();

    let (snapshot, undo) = run_to_finish(TransferKind::Move, vec![src.clone()], root.join("dst"));
    assert_eq!(snapshot.status, TransferStatus::Completed);
    assert!(!src.exists());
    let mut history = crate::undo::UndoHistory::default();
    history.push(undo.expect("move undo"));
    assert_eq!(history.undo().unwrap(), "Undid Move 2 folders");
    assert!(src.join("sub").is_dir());
    assert!(dst.join("sub").is_dir() && dst.join("old.txt").exists());
    history.redo().unwrap();
    assert!(!src.exists() && dst.join("sub").is_dir());

    // A file someone put there since keeps the folder at Redo.
    history.undo().unwrap();
    fs::write(src.join("mine.txt"), b"mine").unwrap();
    history.redo().unwrap();
    assert_eq!(fs::read(src.join("mine.txt")).unwrap(), b"mine");
    fs::remove_dir_all(&root).unwrap();
}
