//! The address bar: editing, Tab completion and the inline suggestion.

use super::*;

impl PaneUiState {
    /// Starting a fresh edit replaces the text even when the field already has focus.
    pub(super) fn reset_address_edit(&mut self, initial: Option<SharedString>) {
        self.initial_address = initial;
        self.address_candidates.clear();
        self.address_suggestion = None;
    }
}

impl Workspace {
    pub fn begin_edit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let display = tab.model.pane.location.display_path();
        let ui = &mut tab.ui;
        let input = ui.address_input.clone();
        let initial = input.update(cx, |s, cx| {
            s.set_value(display, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
            s.value()
        });
        ui.reset_address_edit(Some(initial));
        scroll_to_path_end(input, window, cx);
        cx.notify();
    }

    pub(super) fn commit_address_input(
        &mut self,
        tab_id: Uuid,
        raw: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        let Some(initial) = &tab.ui.initial_address else {
            return;
        };
        let target = address_target(raw, initial, &tab.model.pane.location);
        tab.ui.reset_address_edit(None);
        // The field is no longer drawn: keys left on it would reach no workspace binding.
        self.focus_handle.focus(window, cx);
        match target {
            Ok(Some((target, select))) => self.navigate_pane_selecting(target, select, window, cx),
            Ok(None) => cx.notify(),
            Err(message) => {
                self.show_toast(message, ToastKind::Error, cx);
                cx.notify();
            }
        }
    }

    pub(super) fn cancel_address_edit(
        &mut self,
        tab_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            let display = tab.model.pane.location.display_path();
            let ui = &mut tab.ui;
            if ui.initial_address.is_some() {
                ui.reset_address_edit(None);
                ui.address_input
                    .update(cx, |s, cx| s.set_value(display, window, cx));
                cx.notify();
            }
        }
    }

    /// Tab in the address bar: complete the typed directory path like a shell.
    pub fn complete_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let ui = &mut tab.ui;
        let input = ui.address_input.clone();
        let typed = input.read(cx).value().to_string();
        let completion =
            file_manager_core::complete_directory_path(&typed, dirs::home_dir().as_deref());
        ui.address_candidates = completion.candidates;
        if completion.text != typed {
            self.replace_address_text(completion.text, window, cx);
        }
        cx.notify();
    }

    /// Right or End at the end of the address: take the inline suggestion. Otherwise the key
    /// keeps its normal cursor movement.
    pub fn accept_address_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let ui = &mut tab.ui;
        let input = ui.address_input.read(cx);
        let typed = input.value();
        match &ui.address_suggestion {
            Some(rest) if input.cursor() == typed.len() => {
                let text = format!("{typed}{rest}");
                ui.address_candidates.clear();
                self.replace_address_text(text, window, cx);
            }
            _ => cx.propagate(),
        }
    }

    fn replace_address_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let tab_id = tab.model.id;
        let input = tab.ui.address_input.clone();
        input.update(cx, |s, cx| s.set_value(text, window, cx));
        scroll_to_path_end(input, window, cx);
        window.dispatch_action(Box::new(MoveToEnd), cx);
        // `set_value` emits no Change event, so refresh the suggestion here.
        self.refresh_address_suggestion(tab_id, cx);
    }

    pub(super) fn on_address_typed(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            tab.ui.address_candidates.clear();
        }
        self.refresh_address_suggestion(tab_id, cx);
    }

    /// Suggests from the pane's visited folders (newest first), then favorites, then the disk.
    fn refresh_address_suggestion(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        let ui = &mut tab.ui;
        let typed = ui.address_input.read(cx).value();
        ui.address_suggestion = suggest_address(
            &typed,
            &tab.model.pane.history_back,
            &self.settings.pinned_folders,
        );
        cx.notify();
    }
}

/// Only suggest paths that the text field can reproduce. Replacing a byte with `�` can
/// name a different folder, even when that folder exists.
fn suggest_address(typed: &str, history: &[Location], pinned: &[PathBuf]) -> Option<String> {
    let visited = history.iter().rev().filter_map(Location::as_local_path);
    let recent = visited
        .chain(pinned.iter().map(PathBuf::as_path))
        .filter_map(Path::to_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    file_manager_core::suggest_path(typed, &recent, dirs::home_dir().as_deref())
}

/// `set_value` scrolls a long value back to its start, and a select-all does not follow the
/// caret. In a narrow address bar this hides the last folders, which matter most, so scroll the
/// view to the end. The input clamps the offset to the text width it measured in its last
/// layout, which is the old text's width on this frame, so the scroll is repeated on the next.
fn scroll_to_path_end(input: Entity<InputState>, window: &mut Window, cx: &mut gpui_kit::App) {
    let end = gpui_kit::point(px(-1_000_000.), px(0.));
    input.update(cx, |s, cx| s.set_scroll_offset(end, cx));
    window.on_next_frame(move |_, cx| {
        input.update(cx, |s, cx| s.set_scroll_offset(end, cx));
    });
}

/// Where the address `raw` typed over the folder `shown` leads, and the item to select there:
/// an archive file opens as a folder, another file opens its folder with the file selected,
/// and a path below an archive file opens that folder inside it (as the address bar shows
/// one). Empty or unchanged text just ends the edit.
fn address_target(
    raw: &str,
    initial: &str,
    shown: &Location,
) -> Result<Option<(Location, Option<Location>)>, String> {
    // A single-line field drops line breaks. Re-parsing its initial value can open a sibling.
    if raw.trim().is_empty() || raw == initial {
        return Ok(None);
    }
    let target = Location::parse_user_input(raw, shown.as_local_path())
        .ok_or("A relative path needs a folder on disk shown.")?;
    let Some(local) = target.as_local_path() else {
        return Ok(Some((target, None)));
    };
    match local.metadata() {
        Ok(meta) if meta.is_dir() => Ok(Some((target, None))),
        Ok(_) if is_supported_archive(local) => Ok(Some((Location::archive(local, ""), None))),
        Ok(_) => Ok(Some(parent_selecting(local))),
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
            let inside = archive_folder(local)
                .ok_or_else(|| format!("Path not found: {}", local.display()))?;
            Ok(Some((inside, None)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("Path not found: {}", local.display()))
        }
        Err(e) => Err(format!("Cannot access \"{}\": {e}", local.display())),
    }
}

/// `path` as a folder inside the archive file it runs through (`/d/a.zip/inner`); `None` when
/// no part of it is an archive file. Whether the folder is in the archive shows when it lists.
fn archive_folder(path: &Path) -> Option<Location> {
    let archive = path.ancestors().skip(1).find(|part| part.is_file())?;
    let inner = path.strip_prefix(archive).ok()?;
    is_supported_archive(archive).then(|| Location::archive(archive, inner))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;

    /// User decision 2026-12-11: a file's path typed in the address bar opened it as a folder and
    /// showed a listing error; now its folder opens with the file selected.
    #[test]
    fn a_typed_file_path_opens_its_folder_with_the_file_selected() {
        let dir = std::env::temp_dir().join(format!("fm-address-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let shown = Location::local(&dir);
        let typed = |raw: &str| address_target(raw, &shown.display_path(), &shown);
        let file = typed("notes.txt");
        let folder = typed("sub");
        std::fs::remove_dir_all(&dir).unwrap();

        let note = Location::local(dir.join("notes.txt"));
        assert_eq!(file, Ok(Some((Location::local(&dir), Some(note)))));
        assert_eq!(folder, Ok(Some((Location::local(dir.join("sub")), None))));
    }

    /// The address bar shows a folder inside an archive as `/d/a.zip/inner`; Ctrl+L then Enter on
    /// it said "Path not found". It opens that folder in the archive; a missing path that runs
    /// through a plain file or folder is still not found.
    #[test]
    fn a_typed_path_below_an_archive_opens_inside_it() {
        let dir = std::env::temp_dir().join(format!("fm-address-zip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.zip"), "not read here").unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let shown = Location::local(&dir);
        let typed = |raw: &str| address_target(raw, &shown.display_path(), &shown);
        let inside = typed("a.zip/inner/deeper");
        let below_text = typed("notes.txt/inner");
        let missing = typed("gone/inner");
        std::fs::remove_dir_all(&dir).unwrap();

        let zip = dir.join("a.zip");
        assert_eq!(
            inside,
            Ok(Some((Location::archive(&zip, "inner/deeper"), None)))
        );
        assert!(below_text.is_err_and(|e| e.starts_with("Path not found")));
        assert!(missing.is_err_and(|e| e.starts_with("Path not found")));
    }

    #[test]
    fn suggestions_skip_lossy_paths_but_keep_literal_replacement_characters() {
        let raw = Path::new(OsStr::from_bytes(b"/data/dir-\x80"));
        let history = [Location::local("/data/dir-valid"), Location::local(raw)];
        let pinned = [raw.to_owned(), PathBuf::from("/data/dir-�-literal")];
        assert_eq!(
            suggest_address("/data/dir-", &history, &pinned).as_deref(),
            Some("valid")
        );
        assert_eq!(
            suggest_address("/data/dir-", &history[1..], &pinned).as_deref(),
            Some("�-literal")
        );
    }

    #[test]
    fn unchanged_display_text_does_not_open_a_lossy_path() {
        let raw = std::ffi::OsStr::from_bytes(b"/tmp/bad\xffdir");
        let shown = Location::local(raw);
        let initial = shown.display_path();
        assert_eq!(address_target("/tmp/bad�dir", &initial, &shown), Ok(None));
    }

    #[test]
    fn unchanged_single_line_address_keeps_the_folder_with_line_breaks() {
        let shown = Location::local("/data/ne\r\nsted");
        let initial = "/data/nested";
        assert_eq!(address_target(initial, initial, &shown), Ok(None));
    }

    #[test]
    fn an_inaccessible_address_reports_the_filesystem_error() {
        let dir = std::env::temp_dir().join(format!("fm-addr-perms-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let child = dir.join("report.txt");
        std::fs::write(&child, "report").unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o400)).unwrap();
        let shown = Location::local(&dir);
        let result = address_target("report.txt", &shown.display_path(), &shown);
        let metadata = child.metadata();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let error = metadata.unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        let message = result.unwrap_err();
        assert!(message.contains(&error.to_string()), "{message}");
        assert!(message.contains("report.txt"), "{message}");
    }
}
