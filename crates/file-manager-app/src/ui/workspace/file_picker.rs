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
                pane.selected_entries()
                    .into_iter()
                    .filter_map(|e| {
                        e.location
                            .as_local_path()
                            .map(|p| (p.to_path_buf(), e.is_dir()))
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
            self.emit_file_picker_result(vec![dir.join(trimmed)]);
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
                self.emit_file_picker_result(chosen);
            } else if let Some(dir) = active_dir {
                self.emit_file_picker_result(vec![dir]);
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
        self.emit_file_picker_result(chosen);
    }

    pub(super) fn emit_file_picker_result(&self, paths: Vec<PathBuf>) {
        let output = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(ref out_file) = self
            .file_picker
            .as_ref()
            .and_then(|p| p.options.output_file.clone())
        {
            if let Err(err) = std::fs::write(out_file, format!("{output}\n")) {
                // Status 1 means "cancelled" to the portal bridge; this is a failure.
                eprintln!("Failed to write {}: {err}", out_file.display());
                std::process::exit(2);
            }
        } else {
            println!("{output}");
        }
        std::process::exit(0);
    }

    pub fn cancel_file_picker(&self) {
        std::process::exit(1);
    }
}
