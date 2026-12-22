//! Bulk rename dialog controls.

use super::*;
use file_manager_core::count_noun;
use file_manager_ops::BulkRenamePreviewRow;

impl Workspace {
    // --- Bulk Rename, Command Palette & Transparent Archives ---

    pub fn open_bulk_rename_for_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sources = self.bulk_rename_sources();
        if sources.is_empty() {
            self.show_toast(
                "Select local files or folders to bulk rename.",
                ToastKind::Info,
                cx,
            );
            return;
        }

        // Also drops the subscriptions of an open Bulk Rename.
        self.close_overlays();

        let find_input = self.new_bulk_rename_input("Text or regex pattern...", window, cx);
        let replace_input =
            self.new_bulk_rename_input("Replacement ($1, $2 for regex)...", window, cx);
        let template_input =
            self.new_bulk_rename_input("Optional: e.g. photo_{n:03}_{name}", window, cx);
        let ext_input = self.new_bulk_rename_input("Keep original", window, cx);
        find_input.update(cx, |s, cx| s.focus(window, cx));

        self.bulk_rename = Some(BulkRenameState {
            sources,
            find_input,
            replace_input,
            template_input,
            ext_input,
            spec: BulkRenameSpec::default(),
            preview_rows: Vec::new(),
            regex_error: None,
            scroll_handle: UniformListScrollHandle::new(),
        });
        self.recompute_bulk_rename_preview(cx);
    }

    /// The items Bulk Rename works on: the selected local items, or else every listed one.
    fn bulk_rename_sources(&self) -> Vec<PathBuf> {
        let selected = self.selected_local_paths();
        let Some(tab) = self.active_tab().filter(|_| selected.is_empty()) else {
            return selected;
        };
        let pane = &tab.model.pane;
        pane.filtered_indices
            .iter()
            .filter_map(|&idx| pane.entries.get(idx)?.location.as_local_path())
            .map(Path::to_path_buf)
            .collect()
    }

    /// A Bulk Rename text field showing `placeholder`: a change updates the preview, Enter
    /// applies the rename.
    fn new_bulk_rename_input(
        &mut self,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => this.sync_bulk_rename_inputs(cx),
                InputEvent::PressEnter { .. } => this.apply_bulk_rename(window, cx),
                _ => {}
            },
        );
        self.bulk_rename_subs.push(sub);
        input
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
        let Some(rows) = self.confirmed_bulk_rename_rows(cx) else {
            return;
        };
        match execute_bulk_rename(&rows) {
            Ok(undo_action) => self.finish_bulk_rename(&rows, undo_action, window, cx),
            Err(err) => self.show_toast(err, ToastKind::Error, cx),
        }
    }

    /// The preview rows to apply: `None` when the Find pattern is wrong, or when the files
    /// changed since the preview was made (another program, or a {date} rule), so only the
    /// names the user saw are applied.
    fn confirmed_bulk_rename_rows(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<Vec<BulkRenamePreviewRow>> {
        let shown = self.bulk_rename.as_ref()?.preview_rows.clone();
        self.recompute_bulk_rename_preview(cx);
        let bulk_rename = self.bulk_rename.as_ref()?;
        if bulk_rename.regex_error.is_some() {
            return None;
        }
        if bulk_rename.preview_rows != shown {
            self.show_toast(
                "The files changed; check the new preview and rename again.",
                ToastKind::Error,
                cx,
            );
            return None;
        }
        Some(shown)
    }

    /// Records the Undo of a finished Bulk Rename, closes it and keeps the renamed items
    /// selected (an unchanged one keeps its name).
    fn finish_bulk_rename(
        &mut self,
        rows: &[BulkRenamePreviewRow],
        undo_action: UndoAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let renamed_count = match &undo_action {
            UndoAction::BulkRename { pairs } => pairs.len(),
            _ => 0,
        };
        // Pins follow the finished renames.
        if let UndoAction::BulkRename { pairs } = &undo_action {
            self.follow_pins_after_moves(pairs, cx);
        }
        self.undo_history.push(undo_action);
        self.close_bulk_rename(window, cx);
        if let Some(tab) = self.active_tab_mut() {
            tab.model.pane.pending_selection = rows
                .iter()
                .map(|row| Location::local(&row.destination))
                .collect();
        }
        self.refresh_pane(cx);
        let renamed = format!("Renamed {}", count_noun(renamed_count, "item"));
        self.show_toast(
            match crate::shortcuts::hint("undo", cx) {
                Some(key) => format!("{renamed} ({key} to undo)"),
                None => renamed,
            },
            ToastKind::Success,
            cx,
        );
    }
}
