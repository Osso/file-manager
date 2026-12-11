//! Unmounting and ejecting drives.

use super::lifecycle::send_volumes;
use super::*;

impl Workspace {
    /// Measures the drives again off the UI thread, so their usage bars follow a transfer
    /// that just ended (user-approved 2026-12-11).
    pub(super) fn relist_drives(&self) {
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn_blocking(move || send_volumes(&tx));
    }

    /// Unmounts the drive at `mount_point` (with `eject`, also powers it off). Panes showing a
    /// folder or archive on it go Home first, so they do not keep the drive busy; when the drive
    /// is still mounted after a failure, they go back.
    pub fn unmount_volume_at(
        &mut self,
        mount_point: PathBuf,
        eject: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

fn unmounted_message(mount_point: &Path, eject: bool) -> String {
    let name = mount_point.display();
    if eject {
        format!("{name} can be removed now")
    } else {
        format!("Unmounted {name}")
    }
}
