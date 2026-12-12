//! Pause the worker after Keep Both so another file can take the first suffix.

use super::*;

fn paused_transfer(kind: TransferKind, src: &Path, dst: &Path) -> UndoAction {
    let (tx, mut rx) = unbounded();
    let (_, control) = spawn_transfer_job(kind, vec![src.to_owned()], dst.to_owned(), tx);
    while let Ok(Some(event)) = wait_event(&mut rx) {
        match event {
            TransferEvent::Conflict(mut prompt) => {
                assert_eq!(prompt.dest_path, dst.join("sample.txt"));
                assert!(control.toggle_pause());
                prompt.respond(ConflictDecision {
                    resolution: ConflictResolution::KeepBoth,
                    apply_to_all: false,
                });
            }
            TransferEvent::Progress(s) if s.status == TransferStatus::Paused => {
                fs::write(dst.join("sample (2).txt"), b"late").unwrap();
                assert!(!control.toggle_pause());
            }
            TransferEvent::Finished {
                snapshot,
                undo_action,
                ..
            } => {
                assert_eq!(snapshot.status, TransferStatus::Completed);
                return undo_action.expect("missing undo after Keep Both");
            }
            TransferEvent::Progress(_) => {}
        }
    }
    panic!("transfer did not finish");
}

#[test]
fn keep_both_and_undo_leave_the_late_file_intact() {
    let Some(root) = crate::private_trash(
        module_path!(),
        "keep_both_and_undo_leave_the_late_file_intact",
    ) else {
        return;
    };
    for kind in [TransferKind::Copy, TransferKind::Move] {
        let src = root.join("sample.txt");
        let dst = root.join(kind.verb());
        fs::create_dir(&dst).unwrap();
        fs::write(&src, b"payload").unwrap();
        fs::write(dst.join("sample.txt"), b"existing").unwrap();
        let placed = dst.join("sample (3).txt");
        let mut history = crate::UndoHistory::default();
        history.push(paused_transfer(kind, &src, &dst));
        assert_eq!(src.try_exists().unwrap(), kind == TransferKind::Copy);
        assert_eq!(fs::read(&placed).unwrap(), b"payload");
        assert_eq!(fs::read(dst.join("sample (2).txt")).unwrap(), b"late");
        history.undo().unwrap();
        assert!(!placed.try_exists().unwrap());
        assert_eq!(fs::read(dst.join("sample.txt")).unwrap(), b"existing");
        assert_eq!(fs::read(dst.join("sample (2).txt")).unwrap(), b"late");
        assert_eq!(fs::read(src).unwrap(), b"payload");
    }
}
