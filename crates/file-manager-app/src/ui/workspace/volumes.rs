//! Unmounting and ejecting drives.

use super::lifecycle::send_volumes;
use super::*;

impl Workspace {
    /// Measures the drives again off the UI thread, so their free space follows a transfer
    /// or permanent delete that just ended (user-approved 2026-12-11).
    pub(super) fn relist_drives(&self) {
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn_blocking(move || send_volumes(&tx));
    }

    /// Unmounts the drive at `mount_point` (with `eject`, also powers it off). Panes showing a
    /// folder or archive on it go Home first, so they do not keep the drive busy; when the drive
    /// is still mounted after a failure, they go back. Jobs of this window that still use the
    /// drive (transfers, extractions, compressions) are asked about first: confirming cancels
    /// them and waits for them to stop, then the unmount runs as below.
    pub fn unmount_volume_at(
        &mut self,
        mount_point: PathBuf,
        eject: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unmounts_running.contains(&mount_point) {
            return;
        }
        let using_drive = jobs_using_mount(&self.transfers, &mount_point);
        if !using_drive.is_empty() {
            self.active_modal = Some(ActiveModal::ConfirmUnmountJobs {
                mount_point,
                eject,
                count: using_drive.len(),
            });
            cx.notify();
            return;
        }
        self.unmount_volume_now(mount_point, eject, window, cx);
    }

    /// Enter or the confirm button at the unmount question: cancels the jobs on the drive
    /// (recomputed now, so a job that ended meanwhile is not waited for) and waits for the
    /// rest to stop; [`Workspace::proceed_with_unmount`] then unmounts.
    pub fn confirm_unmount_jobs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ActiveModal::ConfirmUnmountJobs {
            mount_point, eject, ..
        }) = self.active_modal.take()
        else {
            return;
        };
        let job_ids = jobs_using_mount(&self.transfers, &mount_point);
        self.unmounts_running.insert(mount_point.clone());
        self.unmount_pending = Some(PendingUnmount {
            mount_point: mount_point.clone(),
            eject,
            job_ids: job_ids.clone(),
        });
        for job_id in &job_ids {
            self.cancel_transfer(*job_id, cx);
        }
        self.proceed_with_unmount(window, cx);
        cx.notify();
    }

    /// Runs the pending unmount once every job it cancelled has stopped (terminal, or
    /// dismissed from the drawer while it ran); called whenever a job ends.
    pub(super) fn proceed_with_unmount(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.unmount_pending.clone() else {
            return;
        };
        let still_running = pending.job_ids.iter().any(|job_id| {
            self.transfers
                .iter()
                .find(|j| j.snapshot.job_id == *job_id)
                .is_some_and(|j| !j.snapshot.status.is_terminal())
        });
        if still_running {
            return;
        }
        self.unmount_pending = None;
        self.unmount_volume_now(pending.mount_point, pending.eject, window, cx);
    }

    /// Unmounts or ejects `mount_point` now (see [`Workspace::unmount_volume_at`]).
    fn unmount_volume_now(
        &mut self,
        mount_point: PathBuf,
        eject: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unmounts_running.insert(mount_point.clone());
        let moved = self.move_panes_off(&mount_point, window, cx);
        let tx = self.bg_tx.clone();
        // The mount watcher updates Drives when the drive goes.
        tokio_runtime().spawn(async move {
            let point = mount_point.clone();
            let job = move || {
                let result =
                    unmount_volume(&point, eject).map(|()| unmounted_message(&point, eject));
                // A mount point that cannot be read is no drive to go back to.
                let still_mounted = result.is_err()
                    && matches!(file_manager_platform::is_mount_root(&point), Ok(true));
                (result, still_mounted)
            };
            let failed = if eject {
                "Eject failed"
            } else {
                "Unmount failed"
            };
            // A worker that died left the drive as it was.
            let (result, still_mounted) = tokio::task::spawn_blocking(job)
                .await
                .unwrap_or_else(|e| (Err(format!("{failed}: {e}")), true));
            let _ = tx.unbounded_send(BgEvent::Drive(DriveEvent::UnmountFinished {
                mount_point,
                moved: if still_mounted { moved } else { Vec::new() },
                result,
            }));
        });
    }

    /// Shows how the unmount of `mount_point` ended; `moved` are the panes to send back to it.
    pub(super) fn apply_unmount_result(
        &mut self,
        mount_point: &Path,
        moved: Vec<Uuid>,
        result: Result<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unmounts_running.remove(mount_point);
        match result {
            Ok(msg) => self.show_toast(msg, ToastKind::Success, cx),
            Err(err) => self.show_toast(err, ToastKind::Error, cx),
        }
        if moved.is_empty() {
            return;
        }
        // A pane moved on since is left where it is.
        let back_to_drive = |pane: &mut PaneModel| {
            let left_for_home = pane.location == Location::home()
                && pane
                    .history_back
                    .last()
                    .is_some_and(|loc| is_on_drive(loc, mount_point));
            if left_for_home { pane.go_back() } else { None }
        };
        for tab_id in moved {
            self.step_pane(tab_id, back_to_drive, window, cx);
        }
        self.sync_preview_for_selection(cx);
        self.save_session(Some(window), cx);
    }

    /// Sends every pane whose folder or archive is below `mount_point` Home; the panes moved.
    fn move_panes_off(
        &mut self,
        mount_point: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Uuid> {
        let on_drive: Vec<Uuid> = self
            .tabs
            .iter()
            .filter(|tab| is_on_drive(&tab.model.pane.location, mount_point))
            .map(|tab| tab.model.id)
            .collect();
        let go_home = |pane: &mut PaneModel| {
            let home = Location::home();
            pane.navigate_to(home.clone()).then_some(home)
        };
        let moved = on_drive
            .into_iter()
            .filter(|&tab_id| self.step_pane(tab_id, go_home, window, cx))
            .collect();
        self.sync_preview_for_selection(cx);
        self.save_session(Some(window), cx);
        moved
    }
}

/// Whether `location` is a folder or an archive on the drive mounted at `mount_point`.
fn is_on_drive(location: &Location, mount_point: &Path) -> bool {
    match location {
        Location::Local(path) => path.starts_with(mount_point),
        Location::Archive { archive_path, .. } => archive_path.starts_with(mount_point),
        _ => false,
    }
}

/// The ids of the jobs in `jobs` that have not finished and use the drive at
/// `mount_point`: a source, the target folder, or the archive a job reads or writes
/// is at or under the mount point. `Path::starts_with` is component-wise, so `/mnt/ab`
/// is not on the drive mounted at `/mnt/a`.
pub(super) fn jobs_using_mount(jobs: &[TransferJobState], mount_point: &Path) -> Vec<Uuid> {
    jobs.iter()
        .filter(|job| !job.snapshot.status.is_terminal())
        .filter(|job| job_uses_mount(job, mount_point))
        .map(|job| job.snapshot.job_id)
        .collect()
}

fn job_uses_mount(job: &TransferJobState, mount_point: &Path) -> bool {
    let on_drive = |path: &Path| path.starts_with(mount_point);
    on_drive(&job.snapshot.target_dir)
        || job.sources.iter().any(|source| on_drive(source))
        || job.archive_path.as_deref().is_some_and(on_drive)
}

#[cfg(test)]
mod tests;

fn unmounted_message(mount_point: &Path, eject: bool) -> String {
    let name = mount_point.display();
    if eject {
        format!("{name} can be removed now")
    } else {
        format!("Unmounted {name}")
    }
}
