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
        let selection = self.picker_selection(opts.multiple);
        match picker_choice(selection, opts.directory, opts.multiple, active_dir) {
            Ok(chosen) => self.emit_file_picker_result(chosen, cx),
            Err(reason) => self.show_toast(reason, ToastKind::Error, cx),
        }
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
            .filter_map(|e| Some((e.location.as_local_path()?.to_path_buf(), e.is_dir())))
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
        let trimmed = match save_file_name(&raw_name) {
            Ok(name) => name,
            Err(message) => return self.show_toast(message, ToastKind::Error, cx),
        };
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
    pub(super) fn emit_file_picker_result(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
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
            eprintln!("file-manager: failed to write {target}: {err}");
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

/// What an Open picker returns for `selection` (path, is a folder; the cursor item first):
/// the selected folders (else the folder shown, `active_dir`) when choosing folders, else the
/// selected files; only the first unless `multiple`. `Err` is why nothing can be returned.
fn picker_choice(
    selection: Vec<(PathBuf, bool)>,
    directory: bool,
    multiple: bool,
    active_dir: Option<PathBuf>,
) -> Result<Vec<PathBuf>, &'static str> {
    let wanted = selection
        .into_iter()
        .filter(|&(_, is_dir)| is_dir == directory)
        .map(|(path, _)| path)
        .take(if multiple { usize::MAX } else { 1 });
    let chosen: Vec<PathBuf> = wanted.collect();
    match (chosen.is_empty(), directory) {
        (false, _) => Ok(chosen),
        (true, true) => active_dir
            .map(|dir| vec![dir])
            .ok_or("Select a local folder."),
        (true, false) => Err("Select one or more files."),
    }
}

/// The name typed in the save picker, trimmed. It is a name, not a path: the file goes in the
/// folder shown.
fn save_file_name(raw: &str) -> Result<&str, &'static str> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("Enter a file name to save.");
    }
    if name.contains('/') || name == "." || name == ".." {
        return Err("A file name cannot contain / or be . or ..");
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::{picker_choice, save_file_name};

    #[test]
    fn a_save_name_is_trimmed_and_must_be_a_plain_name() {
        assert_eq!(save_file_name("  notes.txt "), Ok("notes.txt"));
        assert_eq!(save_file_name(".hidden"), Ok(".hidden"));
        assert_eq!(save_file_name("   "), Err("Enter a file name to save."));
        for bad in ["a/b.txt", "/etc/passwd", ".", " .. "] {
            assert_eq!(
                save_file_name(bad),
                Err("A file name cannot contain / or be . or .."),
                "{bad}"
            );
        }
    }
    use std::path::PathBuf;

    #[test]
    fn an_open_picker_returns_the_selected_items_of_the_wanted_kind() {
        let selection = || {
            vec![
                (PathBuf::from("/d/b.txt"), false),
                (PathBuf::from("/d/sub"), true),
                (PathBuf::from("/d/a.txt"), false),
            ]
        };
        let shown = || Some(PathBuf::from("/d"));
        let paths = |v: &[&str]| v.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(
            picker_choice(selection(), false, true, shown()),
            Ok(paths(&["/d/b.txt", "/d/a.txt"]))
        );
        assert_eq!(
            picker_choice(selection(), false, false, shown()),
            Ok(paths(&["/d/b.txt"]))
        );
        assert_eq!(
            picker_choice(selection(), true, false, shown()),
            Ok(paths(&["/d/sub"]))
        );
        // Choosing folders with none selected returns the folder shown.
        assert_eq!(
            picker_choice(Vec::new(), true, true, shown()),
            Ok(paths(&["/d"]))
        );
        assert_eq!(
            picker_choice(Vec::new(), true, true, None),
            Err("Select a local folder.")
        );
        let only_folder = vec![(PathBuf::from("/d/sub"), true)];
        assert_eq!(
            picker_choice(only_folder, false, true, shown()),
            Err("Select one or more files.")
        );
    }
}
