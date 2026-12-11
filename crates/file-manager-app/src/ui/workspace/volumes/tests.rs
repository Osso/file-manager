use std::sync::Arc as StdArc;

use super::*;
use file_manager_ops::{TransferControl, TransferKind, TransferStatus};

fn job(
    status: TransferStatus,
    sources: &[&str],
    target_dir: &str,
    archive_path: Option<&str>,
) -> (Uuid, TransferJobState) {
    let job_id = Uuid::new_v4();
    (
        job_id,
        TransferJobState {
            snapshot: TransferSnapshot {
                job_id,
                kind: TransferKind::Copy,
                title: String::new(),
                target_dir: PathBuf::from(target_dir),
                status,
                files_done: 0,
                files_total: 0,
                bytes_done: 0,
                bytes_total: 0,
                speed_bytes_per_sec: 0.0,
                current_item: String::new(),
                permissions_not_kept: Vec::new(),
            },
            control: StdArc::new(TransferControl::new()),
            sources: sources.iter().map(PathBuf::from).collect(),
            archive_path: archive_path.map(PathBuf::from),
            selection_at_start: None,
        },
    )
}

/// Unmount asks about the jobs that still use the drive: a running, paused or
/// conflict-waiting job whose source, target or archive is on it counts; a finished
/// job, a job elsewhere, and a prefix sibling (`/mnt/ab` for `/mnt/a`) do not.
#[test]
fn unmount_asks_only_about_jobs_using_the_drive() {
    let (copy_to_drive_id, copy_to_drive) = job(
        TransferStatus::Running,
        &["/home/me/a.txt"],
        "/mnt/a/docs",
        None,
    );
    let (paused_source_on_drive_id, paused_source_on_drive) = job(
        TransferStatus::Paused,
        &["/mnt/a/photo.jpg"],
        "/home/me/Pictures",
        None,
    );
    let (conflict_on_drive_id, conflict_on_drive) = job(
        TransferStatus::WaitingConflict,
        &["/mnt/a"],
        "/home/me",
        None,
    );
    let (extract_from_drive_id, extract_from_drive) = job(
        TransferStatus::Running,
        &["/home/me"],
        "/home/me/out",
        Some("/mnt/a/backup.zip"),
    );
    let (finished_on_drive_id, finished_on_drive) =
        job(TransferStatus::Completed, &["/mnt/a/a.txt"], "/mnt/a", None);
    let (sibling_prefix_id, sibling_prefix) = job(
        TransferStatus::Running,
        &["/mnt/ab/a.txt"],
        "/mnt/ab/docs",
        None,
    );
    let (elsewhere_id, elsewhere) = job(
        TransferStatus::Queued,
        &["/home/me/a.txt"],
        "/home/me/dst",
        None,
    );
    let jobs = vec![
        copy_to_drive,
        paused_source_on_drive,
        conflict_on_drive,
        extract_from_drive,
        finished_on_drive,
        sibling_prefix,
        elsewhere,
    ];

    let on_a = jobs_using_mount(&jobs, Path::new("/mnt/a"));
    assert_eq!(
        on_a,
        vec![
            copy_to_drive_id,
            paused_source_on_drive_id,
            conflict_on_drive_id,
            extract_from_drive_id,
        ],
        "running, paused and conflict-waiting jobs on the drive ask"
    );
    assert!(
        !on_a.contains(&finished_on_drive_id) && !on_a.contains(&elsewhere_id),
        "a finished job and a job elsewhere never ask"
    );
    assert_eq!(
        jobs_using_mount(&jobs, Path::new("/mnt/ab")),
        vec![sibling_prefix_id],
        "the sibling mount is its own drive"
    );
    assert!(
        jobs_using_mount(&jobs, Path::new("/mnt/nowhere")).is_empty(),
        "no job uses a drive it never touches"
    );
    assert!(
        jobs_using_mount(&[], Path::new("/mnt/a")).is_empty(),
        "no jobs: unmount at once"
    );
}
