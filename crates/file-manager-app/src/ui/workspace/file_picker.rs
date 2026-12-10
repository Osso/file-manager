//! External open/save file picker behavior.

use super::*;

impl Workspace {
    /// Ctrl+Enter (or Enter on an item that ends the dialog): returns the save path, the chosen
    /// folders or the chosen files.
    pub fn confirm_file_picker(&mut self, cx: &mut Context<Self>) {
        let Some(opts) = self.file_picker.as_ref().map(|p| p.options.clone()) else {
            return;
        };
        let active_dir = self.active_tab().and_then(|t| {
            t.model
                .pane
                .location
                .as_local_path()
                .map(|p| p.to_path_buf())
        });
        if opts.save {
            self.confirm_save_picker(active_dir, cx);
            return;
        }
        let (dirs, files): (Vec<_>, Vec<_>) = self
            .picker_selection(opts.multiple)
            .into_iter()
            .partition(|(_, is_dir)| *is_dir);
        let paths = |items: Vec<(PathBuf, bool)>| -> Vec<PathBuf> {
            let paths = items.into_iter().map(|(p, _)| p);
            if opts.multiple {
                paths.collect()
            } else {
                paths.take(1).collect()
            }
        };
        let chosen = if opts.directory {
            let dirs = paths(dirs);
            if !dirs.is_empty() {
                dirs
            } else if let Some(dir) = active_dir {
                vec![dir]
            } else {
                self.show_toast("Select a local folder.", ToastKind::Error, cx);
                return;
            }
        } else {
            let files = paths(files);
            if files.is_empty() {
                self.show_toast("Select one or more files.", ToastKind::Error, cx);
                return;
            }
            files
        };
        self.emit_file_picker_result(chosen, cx);
    }

    /// The selected local items, with whether each is a folder (a link to a folder counts).
    /// In single mode the item under the cursor comes first, as with Enter.
    fn picker_selection(&self, multiple: bool) -> Vec<(PathBuf, bool)> {
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        let pane = &tab.model.pane;
        let mut entries = pane.selected_entries();
        if !multiple && let Some(primary) = pane.primary_selected_entry() {
            entries.sort_by_key(|e| e.location != primary.location);
        }
        entries
            .into_iter()
            .filter_map(|e| {
                let path = e.location.as_local_path()?;
                let is_dir = e.is_dir() || (e.is_symlink() && path.is_dir());
                Some((path.to_path_buf(), is_dir))
            })
            .collect()
    }

    /// Save: returns the typed name in `dir`; an existing file asks before it is replaced,
    /// and the answer is the same save again.
    fn confirm_save_picker(&mut self, dir: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(dir) = dir else {
            self.show_toast("Navigate to a local folder to save.", ToastKind::Error, cx);
            return;
        };
        let raw_name = self
            .file_picker
            .as_ref()
            .and_then(|picker| picker.save_input.as_ref())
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
        // Checked again on the answer: the name can have become a folder meanwhile.
        if path.is_dir() {
            self.show_toast(format!("\"{trimmed}\" is a folder."), ToastKind::Error, cx);
            return;
        }
        // Saving again on the name the replace question is about confirms it.
        let confirmed = matches!(
            &self.active_modal,
            Some(ActiveModal::ConfirmReplace { path: asked }) if *asked == path
        );
        if !confirmed && path.symlink_metadata().is_ok() {
            self.active_modal = Some(ActiveModal::ConfirmReplace { path });
            cx.notify();
            return;
        }
        self.emit_file_picker_result(vec![path], cx);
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
