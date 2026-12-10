//! External open/save file picker behavior.

use super::*;

impl Workspace {
    pub fn confirm_file_picker(&mut self, cx: &mut Context<Self>) {
        let Some(ref picker) = self.file_picker else {
            return;
        };
        let opts = picker.options.clone();
        let active_dir = self.active_tab().and_then(|t| {
            t.model
                .pane
                .location
                .as_local_path()
                .map(|p| p.to_path_buf())
        });
        let selected_entries: Vec<(PathBuf, bool)> = self
            .active_tab()
            .map(|t| {
                let pane = &t.model.pane;
                let mut entries = pane.selected_entries();
                // One item is returned in single mode: the one the cursor is on, as with Enter.
                if !opts.multiple
                    && let Some(primary) = pane.primary_selected_entry()
                {
                    entries.sort_by_key(|e| e.location != primary.location);
                }
                entries
                    .into_iter()
                    .filter_map(|e| {
                        let path = e.location.as_local_path()?;
                        // A link to a folder is a folder here.
                        let is_dir = e.is_dir() || (e.is_symlink() && path.is_dir());
                        Some((path.to_path_buf(), is_dir))
                    })
                    .collect()
            })
            .unwrap_or_default();

        if opts.save {
            let Some(dir) = active_dir else {
                self.show_toast("Navigate to a local folder to save.", ToastKind::Error, cx);
                return;
            };
            let raw_name = picker
                .save_input
                .as_ref()
                .map(|inp| inp.read(cx).value().to_string())
                .unwrap_or_default();
            let trimmed = raw_name.trim();
            if trimmed.is_empty() {
                self.show_toast("Enter a file name to save.", ToastKind::Error, cx);
                return;
            }
            // A name, not a path: the file goes in the folder shown.
            if trimmed.contains('/') || trimmed == "." || trimmed == ".." {
                self.show_toast(
                    "A file name cannot contain / or be . or ..",
                    ToastKind::Error,
                    cx,
                );
                return;
            }
            let path = dir.join(trimmed);
            // Saving again on the name the replace question is about confirms it.
            let confirmed = matches!(
                &self.active_modal,
                Some(ActiveModal::ConfirmReplace { path: asked }) if *asked == path
            );
            if !confirmed && path.symlink_metadata().is_ok() {
                if path.is_dir() {
                    self.show_toast(format!("\"{trimmed}\" is a folder."), ToastKind::Error, cx);
                } else {
                    self.active_modal = Some(ActiveModal::ConfirmReplace { path });
                    cx.notify();
                }
                return;
            }
            self.emit_file_picker_result(vec![path], cx);
            return;
        }

        if opts.directory {
            let dirs: Vec<PathBuf> = selected_entries
                .iter()
                .filter(|(_, is_dir)| *is_dir)
                .map(|(p, _)| p.clone())
                .collect();
            if !dirs.is_empty() {
                let chosen = if opts.multiple {
                    dirs
                } else {
                    vec![dirs[0].clone()]
                };
                self.emit_file_picker_result(chosen, cx);
            } else if let Some(dir) = active_dir {
                self.emit_file_picker_result(vec![dir], cx);
            } else {
                self.show_toast("Select a local folder.", ToastKind::Error, cx);
            }
            return;
        }

        let files: Vec<PathBuf> = selected_entries
            .into_iter()
            .filter(|(_, is_dir)| !*is_dir)
            .map(|(p, _)| p)
            .collect();
        if files.is_empty() {
            self.show_toast("Select one or more files.", ToastKind::Error, cx);
            return;
        }
        let chosen = if opts.multiple {
            files
        } else {
            vec![files[0].clone()]
        };
        self.emit_file_picker_result(chosen, cx);
    }

    /// Writes the chosen paths, one per line, as raw path bytes (the portal backend encodes
    /// them for the URI), then exits.
    fn emit_file_picker_result(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        use std::os::unix::ffi::OsStrExt as _;
        if let Some(path) = paths
            .iter()
            .find(|p| p.as_os_str().as_bytes().contains(&b'\n'))
        {
            self.show_toast(
                format!(
                    "Cannot return {}: its name contains a line break",
                    path.display()
                ),
                ToastKind::Error,
                cx,
            );
            return;
        }
        let mut output = Vec::new();
        for path in &paths {
            output.extend_from_slice(path.as_os_str().as_bytes());
            output.push(b'\n');
        }
        let out_file = self
            .file_picker
            .as_ref()
            .and_then(|p| p.options.output_file.clone());
        let written = match &out_file {
            Some(out_file) => std::fs::write(out_file, &output),
            None => std::io::Write::write_all(&mut std::io::stdout(), &output),
        };
        if let Err(err) = written {
            // Status 1 means "cancelled" to the portal bridge; this is a failure.
            let target = out_file.map_or("stdout".to_string(), |p| p.display().to_string());
            eprintln!("Failed to write {target}: {err}");
            std::process::exit(2);
        }
        std::process::exit(0);
    }

    /// Closes the replace question and returns to the name, selected for editing.
    pub fn close_replace_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_modal(cx);
        self.focus_initial_target(window, cx);
    }

    pub fn cancel_file_picker(&self) {
        std::process::exit(1);
    }
}
