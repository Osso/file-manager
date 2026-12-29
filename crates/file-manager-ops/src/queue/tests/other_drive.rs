//! Moves to another drive, with Overwrite through a linked folder and a source that stays.

use super::*;
use std::process::Command;

/// Runs the test named `test` again as root of its own mount namespace, with a private Trash
/// and a drive (tmpfs) mounted at `drive`. `link` leads to that drive; it and the scratch
/// folder each hold an `a.txt`. Returns the scratch folder in that run, `None` in the outer.
fn other_drive_root(test: &str) -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("FM_DRIVE_TEST_ROOT") {
        let root = PathBuf::from(root);
        fs::create_dir(root.join("drive")).unwrap();
        mount(&["-t", "tmpfs", "tmpfs"], &root.join("drive"));
        std::os::unix::fs::symlink(root.join("drive"), root.join("link")).unwrap();
        fs::write(root.join("a.txt"), b"new").unwrap();
        fs::write(root.join("drive/a.txt"), b"old").unwrap();
        return Some(root);
    }
    let root = std::env::temp_dir().join(format!("fm-drive-{}", Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    let out = Command::new("unshare")
        .args(["-rm", "--"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", &format!("{module}::{test}"), "--nocapture"])
        .env("FM_DRIVE_TEST_ROOT", &root)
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

fn mount(args: &[&str], target: &Path) {
    let status = Command::new("mount")
        .args(args)
        .arg(target)
        .status()
        .unwrap();
    assert!(status.success(), "mount {args:?}: {status}");
}

fn move_overwriting(root: &Path) -> (TransferStatus, Option<UndoAction>) {
    let (status, undo, prompts) = run_answering(
        TransferKind::Move,
        vec![root.join("a.txt")],
        root.join("link"),
        ConflictResolution::Overwrite,
    );
    assert_eq!(prompts, 1);
    (status, undo)
}

fn assert_nothing_moved(root: &Path, undo: Option<UndoAction>) {
    assert_eq!(fs::read(root.join("drive/a.txt")).unwrap(), b"old");
    assert!(undo.is_none(), "{undo:?}");
    assert_eq!(file_manager_platform::list_trash_items(), Ok(Vec::new()));
}

/// Someone writes to the source all the time: whatever moment the copy ends, a deleted source
/// would take the later writing with it.
#[test]
fn a_source_that_changes_during_the_move_stays() {
    use std::io::Write as _;
    let Some(root) = other_drive_root("a_source_that_changes_during_the_move_stays") else {
        return;
    };
    const START: u64 = 64 << 20;
    let busy = root.join("a.txt");
    fs::write(&busy, vec![b'x'; START as usize]).unwrap();
    let mut log = File::options().append(true).open(&busy).unwrap();
    let done = AtomicBool::new(false);
    let ((status, undo), added) = std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let mut added = 0;
            while !done.load(Ordering::Relaxed) {
                log.write_all(b"y").unwrap();
                added += 1;
                std::thread::sleep(Duration::from_micros(200));
            }
            added
        });
        let moved = move_overwriting(&root);
        done.store(true, Ordering::Relaxed);
        (moved, writer.join().unwrap())
    });
    assert!(
        matches!(&status, TransferStatus::Failed(e) if e.contains("changed while")),
        "{status:?}"
    );
    assert_eq!(fs::metadata(&busy).unwrap().len(), START + added);
    assert_nothing_moved(&root, undo);
}

/// The copy replaced the destination before the source turned out to be undeletable (it is a
/// mount point here): the destination comes back and nothing is left to undo.
#[test]
fn a_source_that_cannot_be_deleted_gives_the_destination_back() {
    let Some(root) = other_drive_root("a_source_that_cannot_be_deleted_gives_the_destination_back")
    else {
        return;
    };
    let source = root.join("a.txt");
    mount(&["--bind", source.to_str().unwrap()], &source);
    let (status, undo) = move_overwriting(&root);
    assert!(
        matches!(&status, TransferStatus::Failed(e) if e.contains("Removing the original")),
        "{status:?}"
    );
    assert_eq!(fs::read(&source).unwrap(), b"new");
    assert_nothing_moved(&root, undo);
}

/// Redo refused the destination because the move was recorded through the link.
#[test]
fn an_overwrite_through_a_linked_folder_can_be_redone() {
    let Some(root) = other_drive_root("an_overwrite_through_a_linked_folder_can_be_redone") else {
        return;
    };
    let (status, undo) = move_overwriting(&root);
    assert_eq!(status, TransferStatus::Completed);
    let mut history = crate::UndoHistory::default();
    history.push(undo.unwrap());
    history.undo().unwrap();
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"new");
    assert_eq!(fs::read(root.join("drive/a.txt")).unwrap(), b"old");
    history.redo().unwrap();
    assert_eq!(fs::read(root.join("drive/a.txt")).unwrap(), b"new");
    assert!(!root.join("a.txt").exists());
}
