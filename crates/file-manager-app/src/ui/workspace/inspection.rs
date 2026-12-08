//! Checksum and file lock inspection.

use super::*;

impl Workspace {
    pub fn compute_checksums_for_selection(&mut self, cx: &mut Context<Self>) {
        let file_path = self.active_tab().and_then(|t| {
            let entry = t.model.active_pane_ref().primary_selected_entry()?;
            if entry.is_dir() {
                return None;
            }
            entry.location.as_local_path().map(|p| p.to_path_buf())
        });
        let Some(path) = file_path else {
            self.set_toast_simple(
                "Select a local file to compute SHA-256 & MD5 checksums.",
                ToastKind::Info,
                cx,
            );
            return;
        };

        if !self.settings.show_inspector {
            self.settings.show_inspector = true;
            let _ = self.settings.save();
            self.sync_preview_for_selection(cx);
        }

        self.hash_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.hash_cancel = Arc::clone(&cancel);
        self.hash_generation = self.hash_generation.wrapping_add(1);
        let generation = self.hash_generation;
        self.hash_target = Some(path.clone());
        self.hash_state = HashInspectState::Computing;

        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let p_clone = path.clone();
            let result =
                tokio::task::spawn_blocking(move || compute_file_hashes(&p_clone, &cancel))
                    .await
                    .unwrap_or_else(|e| Err(format!("Checksum worker panicked: {e}")));
            let _ = tx.unbounded_send(BgEvent::HashesReady {
                generation,
                path,
                result,
            });
        });
        cx.notify();
    }

    pub fn check_locks_for_selection(&mut self, cx: &mut Context<Self>) {
        let file_path = self.active_tab().and_then(|t| {
            let entry = t.model.active_pane_ref().primary_selected_entry()?;
            if entry.is_dir() {
                return None;
            }
            entry.location.as_local_path().map(|p| p.to_path_buf())
        });
        let Some(path) = file_path else {
            self.set_toast_simple(
                "Select a local file to inspect Windows file locks.",
                ToastKind::Info,
                cx,
            );
            return;
        };

        if !self.settings.show_inspector {
            self.settings.show_inspector = true;
            let _ = self.settings.save();
            self.sync_preview_for_selection(cx);
        }

        self.lock_generation = self.lock_generation.wrapping_add(1);
        let generation = self.lock_generation;
        self.lock_target = Some(path.clone());
        self.lock_status = FileLockStatus::Checking;

        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let p_clone = path.clone();
            let status = tokio::task::spawn_blocking(move || inspect_file_lock(&p_clone))
                .await
                .unwrap_or_else(|e| FileLockStatus::Error(format!("Lock probe failed: {e}")));
            let _ = tx.unbounded_send(BgEvent::LockChecked {
                generation,
                path,
                status,
            });
        });
        cx.notify();
    }
}
