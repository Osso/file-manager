//! External open/save file picker behavior.

use super::*;
use gpui_kit::Div;
use gpui_kit::component::ActiveTheme as _;
use std::ffi::OsStr;

impl Workspace {
    /// Ctrl+Enter (or Enter on an item that ends the dialog): returns the save path, the chosen
    /// folders or the chosen files.
    pub fn confirm_file_picker(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = &self.file_picker else {
            return;
        };
        let opts = &picker.options;
        let pane = self.active_tab().map(|tab| &tab.model.pane);
        if opts.save {
            let dir = pane
                .and_then(|p| p.location.as_local_path())
                .map(Path::to_owned);
            return self.confirm_save_picker(dir, cx);
        }
        match picker_choice(pane, opts.directory, opts.multiple) {
            Ok(chosen) => self.emit_file_picker_result(chosen, cx),
            Err(reason) => self.show_toast(reason, ToastKind::Error, cx),
        }
    }

    /// Save: returns the typed name in `dir`; an existing file asks before it is replaced,
    /// and the answer is the same save again.
    fn confirm_save_picker(&mut self, dir: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(dir) = dir else {
            self.show_toast("Navigate to a local folder to save.", ToastKind::Error, cx);
            return;
        };
        let Some(picker) = self.file_picker.as_ref() else {
            return;
        };
        let typed = picker
            .save_input
            .as_ref()
            .map(|inp| inp.read(cx).value())
            .unwrap_or_default();
        let path = match save_file_name(&typed, picker.save_original.as_deref()) {
            Ok(name) => dir.join(name),
            Err(message) => return self.show_toast(message, ToastKind::Error, cx),
        };
        // Recheck on confirmation: the file may have become a folder or lost access.
        let exists = match check_save_target(&path) {
            Ok(exists) => exists,
            Err(message) => return self.show_toast(message, ToastKind::Error, cx),
        };
        // Saving again on the name the replace question is about confirms it.
        let confirmed = matches!(
            &self.active_modal,
            Some(ActiveModal::ConfirmReplace { path: asked }) if *asked == path
        );
        if exists && !confirmed {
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
        // The portal backend reads one path per line and drops a `\r` before the line end.
        if let Some(path) = paths.iter().find(|p| {
            let bytes = p.as_os_str().as_bytes();
            bytes.contains(&b'\n') || bytes.ends_with(b"\r")
        }) {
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
            .and_then(|p| p.options.output_file.as_deref());
        let written = match out_file {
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

    /// The listing's view of the active filter: installs it on every tab's pane, so only
    /// matching files are listed. The cursor stays on its
    /// item when that item is still listed.
    pub(super) fn apply_picker_filter(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self.active_filter_matcher() else {
            return self.clear_picker_filter(cx);
        };
        for tab in &mut self.tabs {
            tab.model.pane.entry_filter = Some(active.clone());
            tab.model.pane.rebuild_filter();
            tab.reveal_cursor(ScrollStrategy::Nearest);
        }
        self.repeat_filtered_searches(cx);
        cx.notify();
    }

    /// A search tab holds only the best hits the filter accepted: another filter has others.
    fn repeat_filtered_searches(&mut self, cx: &mut Context<Self>) {
        let searches: Vec<Uuid> = self
            .tabs
            .iter()
            .filter(|tab| matches!(tab.model.pane.location, Location::Search { .. }))
            .map(|tab| tab.model.id)
            .collect();
        for tab_id in searches {
            self.reload_pane_by_id(tab_id, cx);
        }
    }

    /// No active filter (none given): every pane lists everything again.
    fn clear_picker_filter(&mut self, cx: &mut Context<Self>) {
        for tab in &mut self.tabs {
            if tab.model.pane.entry_filter.take().is_some() {
                tab.model.pane.rebuild_filter();
                tab.reveal_cursor(ScrollStrategy::Nearest);
            }
        }
        cx.notify();
    }

    /// The active filter as a pane test, or `None` when there is none (a folder picker has
    /// none). A tab opened in the picker gets it too.
    pub(super) fn active_filter_matcher(&self) -> Option<PickerEntryFilter> {
        let filter = self.file_picker.as_ref()?.current_filter()?;
        let matcher = compile_picker_filter(filter);
        Some(PickerEntryFilter::new(move |name| matcher.matches(name)))
    }

    /// Why the picker cannot return `path`: it fails the active filter. Listings never show
    /// such a file, but a global-search hit is not listed through the filter.
    pub(super) fn picker_filter_refusal(&self, path: &Path) -> Option<String> {
        let filter = self.file_picker.as_ref()?.current_filter()?;
        let name = path.file_name()?.to_string_lossy();
        (!compile_picker_filter(filter).matches(&name))
            .then(|| format!("\"{name}\" does not match the \"{}\" filter.", filter.name))
    }

    /// The index `step` filters from the active one, wrapping; `None` without 2+ filters.
    fn stepped_picker_filter(&self, step: isize) -> Option<usize> {
        let picker = self.file_picker.as_ref()?;
        (picker.filters.len() >= 2)
            .then(|| stepped_filter(picker.active_filter, picker.filters.len(), step))
            .flatten()
    }

    /// Ctrl+T / Ctrl+Shift+T in the picker: the next/previous filter. Returns whether the
    /// keys switched (2+ filters); `false` leaves them to their usual action (a new tab).
    pub(super) fn cycle_picker_filter(&mut self, step: isize, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.stepped_picker_filter(step) else {
            return false;
        };
        if let Some(picker) = &mut self.file_picker {
            picker.active_filter = Some(index);
        }
        self.apply_picker_filter(cx);
        self.sync_preview_for_selection(cx);
        true
    }
}

/// Single selection prefers the selected cursor item. Otherwise use the first
/// eligible local item in visible order, or all eligible items in multiple mode.
fn picker_choice(
    pane: Option<&PaneModel>,
    directory: bool,
    multiple: bool,
) -> Result<Vec<PathBuf>, &'static str> {
    let primary = pane
        .filter(|_| !multiple)
        .and_then(PaneModel::primary_selected_entry);
    let selected = pane.into_iter().flat_map(PaneModel::iter_selected_entries);
    let candidates = primary.into_iter().chain(selected);
    let eligible = candidates
        .filter(|entry| entry.is_dir() == directory)
        .filter_map(|entry| entry.location.as_local_path());
    let chosen: Vec<_> = eligible
        .take(if multiple { usize::MAX } else { 1 })
        .map(Path::to_owned)
        .collect();
    match (chosen.is_empty(), directory) {
        (false, _) => Ok(chosen),
        (true, true) => pane
            .and_then(|p| p.location.as_local_path())
            .map(|dir| vec![dir.to_owned()])
            .ok_or("Select a local folder."),
        (true, false) => Err("Select one or more files."),
    }
}

/// Whether Save must ask before replacing this entry. A dangling link still exists.
fn check_save_target(path: &Path) -> Result<bool, String> {
    let failed = |err| format!("Cannot check \"{}\": {err}", path.display());
    let entry = match path.symlink_metadata() {
        Ok(entry) => entry,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(failed(err)),
    };
    let is_folder = if entry.is_symlink() {
        match path.metadata() {
            Ok(target) => target.is_dir(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
            Err(err) => return Err(failed(err)),
        }
    } else {
        entry.is_dir()
    };
    if is_folder {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!("\"{name}\" is a folder."));
    }
    Ok(true)
}

/// Only typed names are trimmed. Never reconstruct a picked name from the field's text.
fn save_file_name<'a>(
    typed: &'a str,
    original: Option<&'a OsStr>,
) -> Result<&'a OsStr, &'static str> {
    let name = original.unwrap_or_else(|| OsStr::new(typed.trim()));
    if name.is_empty() {
        return Err("Enter a file name to save.");
    }
    if name.as_encoded_bytes().contains(&b'/') || name == "." || name == ".." {
        return Err("A file name cannot contain / or be . or ..");
    }
    Ok(name)
}

/// Bottom bar of picker mode: title, optional save-name field, Cancel and confirm buttons.
pub(super) fn render_file_picker_bar(
    picker: &FilePickerState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let (title_hint, confirm_label) = picker_labels(&picker.options);
    h_flex()
        .id("file-picker-bar")
        .w_full()
        .h(px(46.))
        .px_3p5()
        .gap_3()
        .items_center()
        .justify_between()
        .bg(solid(p.bg_elevated))
        .border_t_1()
        .border_color(solid(p.border))
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child(title_hint),
        )
        .children(picker_filter_hints(picker, p))
        .when_some(picker.save_input.as_ref(), |bar, inp| {
            bar.child(render_save_name_field(inp, cx))
        })
        .child(render_picker_buttons(confirm_label, cx))
}

/// The active filter's name, and "Ctrl+T: next filter" when there is another to switch to.
fn picker_filter_hints(picker: &FilePickerState, p: Palette) -> Vec<Div> {
    let can_cycle = picker.filters.len() >= 2;
    let label = picker.current_filter().map(|filter| {
        div()
            .truncate()
            .text_xs()
            .text_color(solid(p.text_muted))
            .child(filter.name.clone())
    });
    let hint = can_cycle.then(|| {
        div()
            .flex_shrink_0()
            .text_xs()
            .text_color(solid(p.text_muted))
            .child("Ctrl+T: next filter")
    });
    label.into_iter().chain(hint).collect()
}

impl FilePickerState {
    fn current_filter(&self) -> Option<&PickerFilter> {
        self.filters.get(self.active_filter?)
    }
}

fn compile_picker_filter(filter: &PickerFilter) -> FilterMatcher<'static> {
    refresh_mime_db_if_changed();
    FilterMatcher::new(mime_db(), filter)
}

/// The bar's title (the portal's, else one for the picker kind) and the confirm button label.
fn picker_labels(options: &FilePickerOptions) -> (SharedString, &'static str) {
    let (default_title, confirm_label) = if options.save {
        ("Save File", "Save")
    } else if options.directory {
        ("Choose Folder", "Select Folder")
    } else if options.multiple {
        ("Choose Files", "Open")
    } else {
        ("Choose File", "Open")
    };
    let title = options
        .title
        .clone()
        .unwrap_or_else(|| default_title.to_string());
    (title.into(), confirm_label)
}

fn render_save_name_field(inp: &Entity<InputState>, cx: &Context<Workspace>) -> impl IntoElement {
    crate::theme::InputWell {
        state: inp.clone(),
        frame: div()
            .id("save-well")
            .flex_1()
            .max_w(px(420.))
            .h(gpui_widgets::dp(32.))
            .px_2()
            .rounded(cx.theme().radius_lg)
            .child(crate::theme::field_editor(inp, Size::Small)),
    }
}

fn render_picker_buttons(
    confirm_label: &'static str,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .gap_2()
        .items_center()
        .child(
            Button::new("picker-cancel")
                .small()
                .label("Cancel")
                .on_click(cx.listener(|this, _, _, _| {
                    this.cancel_file_picker();
                })),
        )
        .child(
            Button::new("picker-confirm")
                .small()
                .primary()
                .label(confirm_label)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_file_picker(cx);
                })),
        )
}

#[cfg(test)]
mod tests {
    use super::{OsStr, check_save_target, picker_choice, save_file_name};
    use crate::ui::workspace::{FileEntry, FileKind, Location, PaneModel, PreviewStamp};
    use file_manager_core::{
        EntryFlags, FilterRule, PickerEntryFilter, PickerFilter, ViewMode, stepped_filter,
    };
    use file_manager_platform::{FilePickerOptions, FilterMatcher, MimeDb, resolve_picker_filters};
    use std::path::PathBuf;
    use std::sync::Arc;

    /// A listing's entries: two files and a folder, in listed order.
    fn sample_entries() -> Vec<FileEntry> {
        let file = |name: &str, is_dir: bool| FileEntry {
            name: name.to_string(),
            extension: String::new(),
            location: Location::local(format!("/data/{name}")),
            kind: if is_dir {
                FileKind::Folder
            } else {
                FileKind::Other
            },
            size: Some(1),
            modified_secs: 0,
            created_secs: 0,
            preview_stamp: PreviewStamp::default(),
            type_label: "File".to_string(),
            flags: if is_dir {
                EntryFlags::IS_DIR
            } else {
                EntryFlags::empty()
            },
        };
        vec![
            file("a.txt", false),
            file("sub", true),
            file("b.png", false),
        ]
    }

    fn listed_names(pane: &PaneModel) -> Vec<String> {
        pane.filtered_indices
            .iter()
            .map(|&idx| pane.entries[idx].name.clone())
            .collect()
    }

    /// The matcher a pane test is built from, for `filter` in `db`.
    fn entry_filter(db: &'static MimeDb, filter: &PickerFilter) -> PickerEntryFilter {
        let matcher = Arc::new(FilterMatcher::new(db, filter));
        PickerEntryFilter::new(move |name| matcher.matches(name))
    }

    /// The fixture database as a process-static, as the app's own `mime_db()` is.
    fn static_db(dir: &PathBuf) -> &'static MimeDb {
        Box::leak(Box::new(MimeDb::from_dirs(std::slice::from_ref(dir))))
    }

    /// A picker pane over a listing keeps only the folders and the matching files.
    #[test]
    fn a_picker_listing_hides_non_matching_files_but_keeps_folders() {
        let dir = fixture_mime_dir("listing");
        let db = static_db(&dir);
        let filter = PickerFilter {
            name: "Images".to_string(),
            rules: vec![FilterRule::Mime("image/png".to_string())],
        };
        let mut pane = PaneModel::new(Location::local("/data"), ViewMode::Details, false);
        pane.set_entries(sample_entries());
        pane.entry_filter = Some(entry_filter(db, &filter));
        pane.rebuild_filter();
        assert_eq!(listed_names(&pane), ["sub", "b.png"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Moving to the next filter keeps the cursor on its item while it still matches, and
    /// otherwise restores it at its old position, as `rebuild_filter` does for a deleted file.
    #[test]
    fn switching_filter_keeps_the_cursor_on_a_still_visible_item() {
        let dir = fixture_mime_dir("cursor");
        let db = static_db(&dir);
        let images = PickerFilter {
            name: "Images".to_string(),
            rules: vec![FilterRule::Mime("image/png".to_string())],
        };
        let texts = PickerFilter {
            name: "Texts".to_string(),
            rules: vec![FilterRule::Glob("*.txt".to_string())],
        };
        let mut pane = PaneModel::new(Location::local("/data"), ViewMode::Details, false);
        pane.set_entries(sample_entries());
        // Cursor on b.png under Images (listed: sub, b.png).
        pane.entry_filter = Some(entry_filter(db, &images));
        pane.rebuild_filter();
        pane.selection.select_only(1);
        assert_eq!(pane.primary_selected_entry().unwrap().name, "b.png");
        // Texts lists a.txt, sub. The cursor item is gone: the item now at its old position
        // (index 1, a.txt) takes over, as restore_selection does for a deleted file.
        pane.entry_filter = Some(entry_filter(db, &texts));
        pane.rebuild_filter();
        assert_eq!(pane.primary_selected_entry().unwrap().name, "a.txt");
        // Back to Images: the cursor item is not listed there either; the item at its old
        // position (index 1, b.png) takes over.
        pane.entry_filter = Some(entry_filter(db, &images));
        pane.rebuild_filter();
        assert_eq!(pane.primary_selected_entry().unwrap().name, "b.png");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The active index steps through the resolved filters, wrapping both ways.
    #[test]
    fn cycling_steps_and_wraps() {
        let filters: Vec<PickerFilter> = ["A", "B", "C"]
            .iter()
            .map(|name| PickerFilter {
                name: name.to_string(),
                rules: Vec::new(),
            })
            .collect();
        let step =
            |active: Option<usize>, delta: isize| stepped_filter(active, filters.len(), delta);
        assert_eq!(step(Some(0), 1), Some(1));
        assert_eq!(step(Some(2), 1), Some(0));
        assert_eq!(step(Some(0), -1), Some(2));
        assert_eq!(step(None, 1), Some(1));
    }

    /// A shared-mime-info database in a temp XDG data dir (never the user's).
    fn fixture_mime_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir =
            std::env::temp_dir().join(format!("fm-picker-{label}-{}-{nanos}", std::process::id()));
        let mime = dir.join("mime");
        std::fs::create_dir_all(&mime).unwrap();
        std::fs::write(
            mime.join("globs2"),
            "50:image/png:*.png\n50:text/plain:*.txt\n",
        )
        .unwrap();
        dir
    }

    /// Resolution of the CLI options via the platform helper (the app's one call site).
    #[test]
    fn resolves_the_cli_options_filters() {
        let opts = FilePickerOptions {
            save: false,
            multiple: false,
            directory: false,
            initial_dir: None,
            initial_name: None,
            output_file: None,
            title: None,
            filters: vec![PickerFilter {
                name: "A".to_string(),
                rules: Vec::new(),
            }],
            current_filter: Some(PickerFilter {
                name: "B".to_string(),
                rules: Vec::new(),
            }),
        };
        let (filters, active) = resolve_picker_filters(&opts);
        assert_eq!(filters.len(), 2);
        assert_eq!(active, Some(1));
    }

    #[test]
    fn a_save_target_check_distinguishes_missing_entries_from_access_errors() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = std::env::temp_dir().join(format!("fm-save-{}", std::process::id()));
        let dir = root.join("dir");
        let file = dir.join("existing");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, b"original").unwrap();
        symlink(&dir, root.join("folder-link")).unwrap();
        symlink(&file, root.join("file-link")).unwrap();
        symlink("missing", root.join("broken")).unwrap();
        assert_eq!(check_save_target(&dir.join("new")), Ok(false));
        assert_eq!(check_save_target(&file), Ok(true));
        assert_eq!(check_save_target(&root.join("broken")), Ok(true));
        assert_eq!(check_save_target(&root.join("file-link")), Ok(true));
        assert_eq!(
            check_save_target(&root.join("folder-link")),
            Err("\"folder-link\" is a folder.".into())
        );
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o400)).unwrap();
        let direct = check_save_target(&file);
        let linked = check_save_target(&root.join("file-link"));
        let error = file.symlink_metadata().unwrap_err();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        for result in [direct, linked] {
            assert!(result.unwrap_err().contains(&error.to_string()));
        }
    }

    #[test]
    fn an_unedited_save_name_keeps_its_bytes_but_cannot_escape_the_folder() {
        use std::os::unix::ffi::OsStrExt;
        let picked = OsStr::from_bytes(b" note-\x80.txt ");
        let label = picked.to_string_lossy();
        assert_eq!(save_file_name(&label, Some(picked)), Ok(picked));
        assert_eq!(save_file_name(&label, None), Ok(OsStr::new("note-�.txt")));
        for invalid in ["", ".", "..", "../outside", "/absolute"] {
            assert!(save_file_name(invalid, Some(OsStr::new(invalid))).is_err());
        }
    }

    #[test]
    fn a_typed_save_name_is_trimmed_and_must_be_a_plain_name() {
        assert_eq!(
            save_file_name("  notes.txt ", None),
            Ok(OsStr::new("notes.txt"))
        );
        assert_eq!(save_file_name(".hidden", None), Ok(OsStr::new(".hidden")));
        assert_eq!(
            save_file_name("   ", None),
            Err("Enter a file name to save.")
        );
        for bad in ["a/b.txt", "/etc/passwd", ".", " .. "] {
            assert_eq!(
                save_file_name(bad, None),
                Err("A file name cannot contain / or be . or .."),
                "{bad}"
            );
        }
    }

    #[test]
    fn an_open_picker_returns_the_selected_items_of_the_wanted_kind() {
        let mut pane = PaneModel::new(Location::local("/data"), ViewMode::Details, false);
        pane.set_presorted_entries(sample_entries());
        pane.selection.select_all(3);
        let paths = |v: &[&str]| v.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(
            picker_choice(Some(&pane), false, true),
            Ok(paths(&["/data/a.txt", "/data/b.png"]))
        );
        assert_eq!(
            picker_choice(Some(&pane), false, false),
            Ok(paths(&["/data/b.png"]))
        );
        assert_eq!(
            picker_choice(Some(&pane), true, false),
            Ok(paths(&["/data/sub"]))
        );
        pane.selection.focus(1);
        assert_eq!(
            picker_choice(Some(&pane), false, false),
            Ok(paths(&["/data/a.txt"]))
        );
    }

    #[test]
    fn only_folder_pickers_return_the_current_directory_without_a_matching_selection() {
        let mut pane = PaneModel::new(Location::local("/data"), ViewMode::Details, false);
        pane.set_presorted_entries(sample_entries());
        assert_eq!(
            picker_choice(Some(&pane), true, true),
            Ok(vec![PathBuf::from("/data")])
        );
        assert_eq!(
            picker_choice(None, true, true),
            Err("Select a local folder.")
        );
        pane.selection.select_only(1);
        assert_eq!(
            picker_choice(Some(&pane), false, true),
            Err("Select one or more files.")
        );
    }
}
