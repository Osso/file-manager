//! The address bar: editing, Tab completion and the inline suggestion.

use super::*;

impl Workspace {
    pub fn begin_edit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let display = tab.model.pane.location.display_path();
        let ui = &mut tab.ui;
        ui.editing_address = true;
        let input = ui.address_input.clone();
        input.update(cx, |s, cx| {
            s.set_value(display, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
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
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) {
            let ui = &mut tab.ui;
            ui.editing_address = false;
            ui.address_candidates.clear();
            ui.address_suggestion = None;
        }
        // The field is no longer drawn: keys left on it would reach no workspace binding.
        self.focus_handle.focus(window, cx);
        let shown = self
            .tabs
            .iter()
            .find(|t| t.model.id == tab_id)
            .and_then(|t| t.model.pane.location.as_local_path().map(Path::to_path_buf));
        match address_target(raw, shown.as_deref()) {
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
            if ui.editing_address {
                ui.editing_address = false;
                ui.address_candidates.clear();
                ui.address_suggestion = None;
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
        let Some(tab) = self.active_tab() else {
            return;
        };
        let ui = &tab.ui;
        let input = ui.address_input.read(cx);
        let typed = input.value().to_string();
        match &ui.address_suggestion {
            Some(rest) if input.cursor() == typed.len() => {
                let text = format!("{typed}{rest}");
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
        let pinned: Vec<PathBuf> = self.settings.pinned_folders.clone();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.model.id == tab_id) else {
            return;
        };
        let recent: Vec<String> = tab
            .model
            .pane
            .history_back
            .iter()
            .rev()
            .filter_map(|loc| loc.as_local_path().map(Path::to_path_buf))
            .chain(pinned)
            .map(|path| path.display().to_string())
            .collect();
        let ui = &mut tab.ui;
        let typed = ui.address_input.read(cx).value().to_string();
        ui.address_suggestion =
            file_manager_core::suggest_path(&typed, &recent, dirs::home_dir().as_deref());
        cx.notify();
    }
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
/// one). `None` for empty text; an error for a path that does not exist, or a relative one
/// with no folder on disk shown.
pub(super) fn address_target(
    raw: &str,
    shown: Option<&Path>,
) -> Result<Option<(Location, Option<String>)>, String> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let target = Location::parse_user_input(raw, shown)
        .ok_or("A relative path needs a folder on disk shown.")?;
    let Some(local) = target.as_local_path() else {
        return Ok(Some((target, None)));
    };
    if !local.exists() {
        return archive_folder(local)
            .map(|inside| Some((inside, None)))
            .ok_or_else(|| format!("Path not found: {}", local.display()));
    }
    if local.is_dir() {
        return Ok(Some((target, None)));
    }
    if is_supported_archive(local) {
        return Ok(Some((Location::archive(local, ""), None)));
    }
    Ok(Some(parent_selecting(local)))
}

/// `path` as a folder inside the archive file it runs through (`/d/a.zip/inner`); `None` when
/// no part of it is an archive file. Whether the folder is in the archive shows when it lists.
fn archive_folder(path: &Path) -> Option<Location> {
    let archive = path.ancestors().skip(1).find(|part| part.is_file())?;
    let inner = path.strip_prefix(archive).ok()?.to_str()?;
    is_supported_archive(archive).then(|| Location::archive(archive, inner))
}
