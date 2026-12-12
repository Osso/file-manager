//! Undo/redo identity for copies: a copied path now holding a different file
//! refuses the whole undo before anything moves; a now-missing copy is skipped.

use super::*;

/// Runs one scenario in a child process with a private `XDG_DATA_HOME` Trash
/// (`test` is the test function's name), so the real Trash is never touched.
fn run_copy_identity(test: &str, root: &Path, scenario: impl FnOnce(&Path) -> bool) -> bool {
    let root = std::env::var_os("FM_COPY_IDENTITY_TRASH_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.to_path_buf());
    if std::env::var_os("FM_COPY_IDENTITY_TRASH_ROOT").is_none() {
        let (_, module) = module_path!().split_once("::").unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("{module}::{test}"), "--nocapture"])
            .env("FM_COPY_IDENTITY_TRASH_ROOT", &root)
            .env("XDG_DATA_HOME", root.join("data"))
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        // A wrong test name runs nothing and still exits 0.
        assert!(
            out.status.success() && log.contains("test result: ok. 1 passed"),
            "{log}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return true;
    }
    scenario(&root)
}

fn copy_identity_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "file_manager_copy_identity_{name}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    root
}

/// The private Trash's items as (original path, payload bytes).
fn trash_contents() -> Vec<(PathBuf, Vec<u8>)> {
    file_manager_platform::list_trash_items()
        .unwrap()
        .into_iter()
        .map(|item| {
            let info: PathBuf = item.id.into();
            let payload = info
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("files")
                .join(info.file_stem().unwrap());
            (item.original_path, fs::read(payload).unwrap())
        })
        .collect()
}

/// Copied `a.txt` and `b.txt` from `src` to `dst`; returns the undo history.
fn copied_pair(root: &Path) -> (PathBuf, PathBuf, crate::UndoHistory) {
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(src.join("a.txt"), b"copy a").unwrap();
    fs::write(src.join("b.txt"), b"copy b").unwrap();
    let (status, undo, prompts) = run_answering(
        TransferKind::Copy,
        vec![src.join("a.txt"), src.join("b.txt")],
        dst.clone(),
        ConflictResolution::Overwrite,
    );
    assert_eq!(prompts, 0);
    assert_eq!(status, TransferStatus::Completed);
    let mut history = crate::UndoHistory::default();
    history.push(undo.unwrap());
    (src, dst, history)
}

/// Another file takes `path`'s place, as if created or renamed there meanwhile.
fn replace_with_unrelated(root: &Path, path: &Path, content: &[u8]) {
    let staging = root.join("staging");
    fs::write(&staging, content).unwrap();
    fs::rename(&staging, path).unwrap();
}

/// Ctrl+Z for a Copy whose second copied path now holds an unrelated file
/// refuses before moving anything: both destinations stay, Trash stays empty.
#[test]
fn undo_copy_refuses_when_a_copied_path_now_holds_another_file() {
    let root = copy_identity_root("replaced");
    assert!(run_copy_identity(
        "undo_copy_refuses_when_a_copied_path_now_holds_another_file",
        &root,
        |root| {
            let (src, dst, mut history) = copied_pair(root);
            let target_b = dst.join("b.txt");
            replace_with_unrelated(root, &target_b, b"unrelated");
            let err = history.undo().unwrap_err();
            assert!(err.contains(&target_b.display().to_string()), "{err}");
            assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"copy a");
            assert_eq!(fs::read(&target_b).unwrap(), b"unrelated");
            assert_eq!(fs::read(src.join("a.txt")).unwrap(), b"copy a");
            assert_eq!(fs::read(src.join("b.txt")).unwrap(), b"copy b");
            assert!(trash_contents().is_empty(), "nothing went to the Trash");
            let _ = fs::remove_dir_all(root);
            true
        },
    ));
}

/// The unrelated file lands on an earlier completed copy while a later file
/// still waits for its conflict answer. Undo of the finished copy refuses
/// the same way: the replaced original stays in the Trash, nothing moves.
#[test]
fn undo_copy_refuses_when_an_earlier_copy_was_replaced_during_the_copy() {
    let root = copy_identity_root("during_copy");
    assert!(run_copy_identity(
        "undo_copy_refuses_when_an_earlier_copy_was_replaced_during_the_copy",
        &root,
        |root| {
            let (src, dst) = (root.join("src"), root.join("dst"));
            fs::create_dir_all(&src).unwrap();
            fs::create_dir_all(&dst).unwrap();
            fs::write(src.join("a.txt"), b"copy a").unwrap();
            fs::write(src.join("b.txt"), b"copy b").unwrap();
            fs::write(dst.join("b.txt"), b"old b").unwrap();

            let (tx, mut rx) = unbounded();
            spawn_transfer_job(
                TransferKind::Copy,
                vec![src.join("a.txt"), src.join("b.txt")],
                dst.clone(),
                tx,
            );
            let mut prompts = 0;
            let mut finished = None;
            while let Ok(Some(ev)) = wait_event(&mut rx) {
                match ev {
                    TransferEvent::Conflict(mut prompt) => {
                        prompts += 1;
                        // a.txt is already copied; swap it out before answering for b.txt.
                        replace_with_unrelated(root, &dst.join("a.txt"), b"unrelated");
                        prompt.respond(ConflictDecision {
                            resolution: ConflictResolution::Overwrite,
                            apply_to_all: false,
                        });
                    }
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
            assert_eq!(prompts, 1);
            let (status, undo) = finished.expect("transfer finished");
            assert_eq!(status, TransferStatus::Completed);
            let mut history = crate::UndoHistory::default();
            history.push(undo.unwrap());

            let target_a = dst.join("a.txt");
            let err = history.undo().unwrap_err();
            assert!(err.contains(&target_a.display().to_string()), "{err}");
            assert_eq!(fs::read(&target_a).unwrap(), b"unrelated");
            assert_eq!(fs::read(dst.join("b.txt")).unwrap(), b"copy b");
            assert_eq!(
                trash_contents(),
                vec![(dst.join("b.txt"), b"old b".to_vec())],
                "only the overwritten original is in the Trash"
            );
            let _ = fs::remove_dir_all(root);
            true
        },
    ));
}

/// A dangling symlink at a copied path is another item there (its metadata
/// exists even though `exists()` does not): undo refuses the same way.
#[test]
fn undo_copy_refuses_when_a_copied_path_now_holds_a_dangling_symlink() {
    use std::os::unix::fs::symlink;
    let root = copy_identity_root("dangling");
    assert!(run_copy_identity(
        "undo_copy_refuses_when_a_copied_path_now_holds_a_dangling_symlink",
        &root,
        |root| {
            let (_, dst, mut history) = copied_pair(root);
            let target_b = dst.join("b.txt");
            let missing = root.join("no-such-target");
            let staging = root.join("staging-link");
            symlink(&missing, &staging).unwrap();
            fs::rename(&staging, &target_b).unwrap();
            let err = history.undo().unwrap_err();
            assert!(err.contains(&target_b.display().to_string()), "{err}");
            assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"copy a");
            assert!(
                fs::symlink_metadata(&target_b)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(fs::read_link(&target_b).unwrap(), missing);
            assert!(trash_contents().is_empty(), "nothing went to the Trash");
            let _ = fs::remove_dir_all(root);
            true
        },
    ));
}

/// A copied file that is simply gone needs no removal: undo still proceeds
/// with the copies that remain.
#[test]
fn undo_copy_skips_a_copied_file_that_is_now_missing() {
    let root = copy_identity_root("missing");
    assert!(run_copy_identity(
        "undo_copy_skips_a_copied_file_that_is_now_missing",
        &root,
        |root| {
            let (src, dst, mut history) = copied_pair(root);
            fs::remove_file(dst.join("b.txt")).unwrap();
            history.undo().unwrap();
            assert!(!dst.join("a.txt").exists());
            assert!(!dst.join("b.txt").exists());
            assert_eq!(fs::read(src.join("a.txt")).unwrap(), b"copy a");
            assert_eq!(fs::read(src.join("b.txt")).unwrap(), b"copy b");
            assert_eq!(
                trash_contents(),
                vec![(dst.join("a.txt"), b"copy a".to_vec())]
            );
            let _ = fs::remove_dir_all(root);
            true
        },
    ));
}
