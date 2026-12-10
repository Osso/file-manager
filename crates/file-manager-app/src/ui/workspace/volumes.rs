//! Unmounting and ejecting drives.

use super::*;

impl Workspace {
    /// Unmounts the drive at `mount_point` (with `eject`, also powers it off). Panes showing a
    /// folder or archive on it go Home first, so they do not keep the drive busy.
    pub fn unmount_volume_at(
        &mut self,
        mount_point: PathBuf,
        eject: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_panes_off(&mount_point, window, cx);
        let name = mount_point.display().to_string();
        let failed = if eject {
            "Eject failed"
        } else {
            "Unmount failed"
        };
        // The mount watcher updates Drives when the drive goes.
        self.spawn_shell_op(failed, false, move || {
            unmount_volume(&mount_point, eject)?;
            Ok(Some(if eject {
                format!("{name} can be removed now")
            } else {
                format!("Unmounted {name}")
            }))
        });
    }

    /// Sends every pane whose folder or archive is below `mount_point` Home. A restored tab not
    /// yet opened loads Home when it is.
    fn move_panes_off(&mut self, mount_point: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let home = Location::home();
        let mut moved = Vec::new();
        for tab in &mut self.tabs {
            let on_drive = match &tab.model.pane.location {
                Location::Local(path) => path.starts_with(mount_point),
                Location::Archive { archive_path, .. } => archive_path.starts_with(mount_point),
                _ => false,
            };
            if on_drive && tab.model.pane.navigate_to(home.clone()) {
                let display = home.display_path();
                tab.ui
                    .address_input
                    .update(cx, |s, cx| s.set_value(display, window, cx));
                tab.ui
                    .filter_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                moved.push(tab.model.id);
            }
        }
        for tab_id in moved {
            if self.deferred_panes.contains(&tab_id) {
                continue;
            }
            self.reload_pane_by_id(tab_id, cx);
            self.rebind_watcher(tab_id, cx);
        }
        self.sync_preview_for_selection(cx);
        self.save_session(Some(window), cx);
    }
}
