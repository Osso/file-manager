//! Bulk rename dialog controls.

use super::*;

impl Workspace {
    // --- Bulk Rename, Command Palette & Transparent Archives ---

    pub fn open_bulk_rename_for_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut sources = self.selected_local_paths();
        if sources.is_empty()
            && let Some(tab) = self.active_tab()
        {
            let pane = &tab.model.pane;
            sources = pane
                .filtered_indices
                .iter()
                .filter_map(|&idx| {
                    pane.entries
                        .get(idx)?
                        .location
                        .as_local_path()
                        .map(|p| p.to_path_buf())
                })
                .collect();
        }
        if sources.is_empty() {
            self.show_toast(
                "Select local files or folders to bulk rename.",
                ToastKind::Info,
                cx,
            );
            return;
        }

        self.context_menu = None;
        self.quicklook_open = false;
        self.stop_video_playback();
        self.active_modal = None;
        self.modal_subs.clear();
        self.drop_global_search();
        self.command_palette = None;
        self.command_palette_subs.clear();

        let find_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Text or regex pattern..."));
        let replace_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("Replacement ($1, $2 for regex)..."));
        let template_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Optional: e.g. photo_{n:03}_{name}")
        });
        let ext_input = cx.new(|cx| InputState::new(window, cx).placeholder("Keep original"));
        find_input.update(cx, |s, cx| s.focus(window, cx));

        let mut subs = Vec::with_capacity(4);
        for input in [&find_input, &replace_input, &template_input, &ext_input] {
            let sub = cx.subscribe_in(
                input,
                window,
                |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::Change => this.sync_bulk_rename_inputs(cx),
                    InputEvent::PressEnter { .. } => this.apply_bulk_rename(window, cx),
                    _ => {}
                },
            );
            subs.push(sub);
        }

        let spec = BulkRenameSpec::default();
        let preview_rows = preview_bulk_rename(&sources, &spec).unwrap_or_default();

        self.bulk_rename_subs = subs;
        self.bulk_rename = Some(BulkRenameState {
            sources,
            find_input,
            replace_input,
            template_input,
            ext_input,
            spec,
            preview_rows,
            regex_error: None,
            scroll_handle: UniformListScrollHandle::new(),
        });
        cx.notify();
    }

    pub fn close_bulk_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bulk_rename.take().is_some() {
            self.bulk_rename_subs.clear();
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    fn sync_bulk_rename_inputs(&mut self, cx: &mut Context<Self>) {
        let Some((find_e, repl_e, tmpl_e, ext_e)) = self.bulk_rename.as_ref().map(|br| {
            (
                br.find_input.clone(),
                br.replace_input.clone(),
                br.template_input.clone(),
                br.ext_input.clone(),
            )
        }) else {
            return;
        };
        let find = find_e.read(cx).value().to_string();
        let replace = repl_e.read(cx).value().to_string();
        let template = tmpl_e.read(cx).value().to_string();
        let ext = ext_e.read(cx).value().to_string();

        if let Some(br) = self.bulk_rename.as_mut() {
            br.spec.find = find;
            br.spec.replace = replace;
            br.spec.template = template;
            br.spec.extension_override = ext;
        }
        self.recompute_bulk_rename_preview(cx);
    }

    fn recompute_bulk_rename_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(br) = self.bulk_rename.as_mut() {
            match preview_bulk_rename(&br.sources, &br.spec) {
                Ok(rows) => {
                    br.preview_rows = rows;
                    br.regex_error = None;
                }
                Err(err) => {
                    br.regex_error = Some(err);
                }
            }
            cx.notify();
        }
    }

    pub fn toggle_bulk_rename_regex(&mut self, cx: &mut Context<Self>) {
        if let Some(br) = self.bulk_rename.as_mut() {
            br.spec.use_regex = !br.spec.use_regex;
        }
        self.recompute_bulk_rename_preview(cx);
    }

    pub fn toggle_bulk_rename_case(&mut self, cx: &mut Context<Self>) {
        if let Some(br) = self.bulk_rename.as_mut() {
            br.spec.case_sensitive = !br.spec.case_sensitive;
        }
        self.recompute_bulk_rename_preview(cx);
    }

    pub fn set_bulk_rename_casing(&mut self, casing: RenameCasing, cx: &mut Context<Self>) {
        if let Some(br) = self.bulk_rename.as_mut() {
            br.spec.casing = casing;
        }
        self.recompute_bulk_rename_preview(cx);
    }

    /// Alt+T: the next casing rule, wrapping around.
    pub fn cycle_bulk_rename_casing(&mut self, cx: &mut Context<Self>) {
        let Some(current) = self.bulk_rename.as_ref().map(|br| br.spec.casing) else {
            return;
        };
        let all = RenameCasing::ALL;
        let index = all.iter().position(|c| *c == current).unwrap_or_default();
        self.set_bulk_rename_casing(all[(index + 1) % all.len()], cx);
    }

    pub fn apply_bulk_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.bulk_rename.as_ref().map(|br| br.preview_rows.clone()) else {
            return;
        };
        // The files may have changed since the preview was made (another program, or a
        // {date} rule): only the names the user saw are applied.
        self.recompute_bulk_rename_preview(cx);
        let Some((rows, has_regex_err)) = self
            .bulk_rename
            .as_ref()
            .map(|br| (br.preview_rows.clone(), br.regex_error.is_some()))
        else {
            return;
        };
        if has_regex_err {
            return;
        }
        if rows != shown {
            self.show_toast(
                "The files changed; check the new preview and rename again.",
                ToastKind::Error,
                cx,
            );
            return;
        }
        match execute_bulk_rename(&rows) {
            Ok(undo_action) => {
                let renamed_count = match &undo_action {
                    UndoAction::BulkRename { pairs } => pairs.len(),
                    _ => 0,
                };
                self.undo_history.push(undo_action);
                self.close_bulk_rename(window, cx);
                self.refresh_pane(cx);
                self.show_toast(
                    format!("Renamed {renamed_count} item(s) (Ctrl+Z to undo)"),
                    ToastKind::Success,
                    cx,
                );
            }
            Err(err) => {
                self.show_toast(err, ToastKind::Error, cx);
            }
        }
    }
}
