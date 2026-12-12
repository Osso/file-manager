//! Make a competing file between choosing a free target and publishing to it.

use super::*;

struct Pending {
    state: WorkerState,
    source: PathBuf,
    target: Target,
    events: futures_channel::mpsc::UnboundedReceiver<TransferEvent>,
}

fn pending(kind: TransferKind, root: &Path, name: &str) -> Pending {
    let source = root.join(name).join("item");
    fs::create_dir(source.parent().unwrap()).unwrap();
    fs::write(&source, name).unwrap();
    let sources = std::slice::from_ref(&source);
    let queued = queued_transfer(kind, sources, root.to_owned());
    let (tx, events) = unbounded();
    let mut state = WorkerState::new(queued, sources, Arc::default(), tx);
    let target = resolve_transfer_target(&mut state, kind, &source, root)
        .unwrap()
        .unwrap();
    Pending {
        state,
        source,
        target,
        events,
    }
}

impl Pending {
    fn publish(self, mut answer: Option<ConflictResolution>) -> Option<UndoAction> {
        let Pending {
            mut state,
            source,
            target,
            mut events,
        } = self;
        let control = state.control.clone();
        let worker = std::thread::spawn(move || {
            let mut done = Completed::default();
            let result = transfer_to(&mut state, &source, target, &mut done);
            let undo = undo_for_transfer(state.kind, done, std::mem::take(&mut state.replaced));
            state.finish(result, undo);
        });
        while let Ok(Some(event)) = wait_event(&mut events) {
            match event {
                TransferEvent::Conflict(mut prompt) => prompt.respond(ConflictDecision {
                    resolution: answer.take().expect("unexpected conflict"),
                    apply_to_all: false,
                }),
                TransferEvent::Finished {
                    snapshot,
                    undo_action,
                    ..
                } => {
                    worker.join().unwrap();
                    assert_eq!(snapshot.status, TransferStatus::Completed);
                    assert!(answer.is_none(), "expected a conflict");
                    return undo_action;
                }
                TransferEvent::Progress(_) => {}
            }
        }
        control.cancel();
        panic!("transfer did not finish");
    }
}

#[test]
fn a_late_outside_file_can_be_skipped_or_kept() {
    let Some(root) =
        crate::private_trash(module_path!(), "a_late_outside_file_can_be_skipped_or_kept")
    else {
        return;
    };
    let dest = root.join("item");
    let copy = pending(TransferKind::Copy, &root, "copy");
    let moved = pending(TransferKind::Move, &root, "move");
    fs::write(&dest, b"outside").unwrap();
    assert!(copy.publish(Some(ConflictResolution::Skip)).is_none());
    assert_eq!(fs::read(&dest).unwrap(), b"outside");
    let mut history = crate::UndoHistory::default();
    history.push(moved.publish(Some(ConflictResolution::KeepBoth)).unwrap());
    assert_eq!(fs::read(root.join("item (2)")).unwrap(), b"move");
    history.undo().unwrap();
    assert_eq!(fs::read(root.join("move/item")).unwrap(), b"move");
    assert_eq!(fs::read(&dest).unwrap(), b"outside");
    assert_eq!(
        fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|ext| ext == "part"))
            .count(),
        0
    );
}

#[test]
fn overlapping_transfers_keep_last_finisher_and_undo_restores_first() {
    let Some(root) = crate::private_trash(
        module_path!(),
        "overlapping_transfers_keep_last_finisher_and_undo_restores_first",
    ) else {
        return;
    };
    let first = pending(TransferKind::Move, &root, "first");
    let last = pending(TransferKind::Copy, &root, "last");
    first.publish(None).unwrap();
    let mut history = crate::UndoHistory::default();
    history.push(last.publish(None).unwrap());
    assert_eq!(fs::read(root.join("item")).unwrap(), b"last");
    history.undo().unwrap();
    assert_eq!(fs::read(root.join("item")).unwrap(), b"first");
}

#[test]
fn replacing_an_overlapping_jobs_file_requires_a_new_decision() {
    let Some(root) = crate::private_trash(
        module_path!(),
        "replacing_an_overlapping_jobs_file_requires_a_new_decision",
    ) else {
        return;
    };
    let first = pending(TransferKind::Copy, &root, "first");
    let last = pending(TransferKind::Move, &root, "last");
    first.publish(None).unwrap();
    let outside = root.join("outside");
    fs::write(&outside, b"external").unwrap();
    fs::rename(outside, root.join("item")).unwrap();
    assert!(last.publish(Some(ConflictResolution::Skip)).is_none());
    assert_eq!(fs::read(root.join("item")).unwrap(), b"external");
    assert_eq!(fs::read(root.join("last/item")).unwrap(), b"last");
}
