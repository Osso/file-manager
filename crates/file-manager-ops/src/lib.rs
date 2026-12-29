//! Asynchronous file transfer queue, conflict resolution, Bulk Rename, and reversible Undo/Redo engine.

pub mod bulk_rename;
pub mod conflict;
pub mod queue;
mod source_stamp;
pub mod undo;

pub use bulk_rename::{
    BulkRenamePreviewRow, BulkRenameSpec, RenameCasing, execute_bulk_rename, preview_bulk_rename,
};
pub use conflict::{ConflictDecision, ConflictPrompt, ConflictResolution, unique_keep_both_path};
pub use queue::{
    LeftOut, TransferControl, TransferEvent, TransferKind, TransferSnapshot, TransferStatus,
    spawn_transfer_job,
};
pub use undo::{
    CopiedItem, DeletedItem, UndoAction, UndoHistory, rename_pairs_two_phase, trash_with_undo,
};

/// Only the child process uses the private Trash. A misspelled test name runs zero tests
/// with exit status 0, so check the test count as well.
#[cfg(test)]
fn private_trash(module: &str, test: &str) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    if let Some(root) = std::env::var_os("FM_TRASH_UNDO_ROOT") {
        let root = PathBuf::from(root);
        assert_eq!(
            std::env::var_os("XDG_DATA_HOME").unwrap(),
            root.join("data")
        );
        return Some(root);
    }
    let root = std::env::temp_dir().join(format!("fm-trash-{test}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let (_, module) = module.split_once("::").unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("{module}::{test}"), "--nocapture"])
        .env("FM_TRASH_UNDO_ROOT", &root)
        .env("XDG_DATA_HOME", root.join("data"))
        .output()
        .unwrap();
    std::fs::remove_dir_all(root).unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && log.contains("test result: ok. 1 passed"),
        "{log}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    None
}
