//! Workspace keyboard shortcuts.

use super::*;
use crate::ui::stepped_row;

impl Workspace {
    /// Ctrl+PageUp / Ctrl+PageDown switch Settings categories.
    /// Settings: ↑ / ↓ (and Ctrl+PageUp / Ctrl+PageDown) step through the categories,
    /// PageUp / PageDown scroll the content.
    fn handle_settings_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let mods = ev.keystroke.modifiers;
        if mods.shift || mods.alt || mods.platform {
            return;
        }
        match (mods.control, ev.keystroke.key.as_str()) {
            (false, "up") | (true, "pageup") => {
                self.set_settings_category(self.settings_category.stepped(-1), cx);
            }
            (false, "down") | (true, "pagedown") => {
                self.set_settings_category(self.settings_category.stepped(1), cx);
            }
            (false, "pageup") => self.scroll_settings_page(-1.0, cx),
            (false, "pagedown") => self.scroll_settings_page(1.0, cx),
            _ => {}
        }
    }

    /// Scrolls the Settings content by 90% of its height, up (`-1.0`) or down (`1.0`).
    fn scroll_settings_page(&mut self, direction: f32, cx: &mut Context<Self>) {
        let scroll = &self.settings_scroll;
        scroll_down_by(scroll, scroll.bounds().size.height * 0.9 * direction);
        cx.notify();
    }

    /// A zoomed PDF page, Markdown and code scroll in QuickLook ([`Workspace::quicklook_scroll`])
    /// when they do not fit.
    fn quicklook_preview_scrolls(&self) -> bool {
        let scrollable = match &self.preview_payload {
            PreviewPayload::Markdown { .. } | PreviewPayload::Code { .. } => true,
            PreviewPayload::Pdf { .. } => !crate::ui::quicklook::is_fit_zoom(self.pdf_zoom),
            _ => false,
        };
        scrollable && self.quicklook_scroll.max_offset().y > px(0.)
    }

    /// Shift+↑ / ↓ scroll the QuickLook preview by a line, Shift+PageUp / PageDown by 90% of
    /// its height.
    fn scroll_quicklook(&mut self, key: &str, window: &Window, cx: &mut Context<Self>) {
        let scroll = &self.quicklook_scroll;
        let step = match key {
            "up" | "down" => window.line_height(),
            _ => scroll.bounds().size.height * 0.9,
        };
        let up = matches!(key, "up" | "pageup");
        scroll_down_by(scroll, if up { -step } else { step });
        cx.notify();
    }

    /// An open modal without a text field holds the focus (see `render`); the text prompt
    /// keeps it in its field, and a transfer conflict prompt over the modal takes it while it
    /// shows (its keys go through the list's focus).
    pub(super) fn modal_takes_focus(&self) -> bool {
        self.conflict_queue.is_empty()
            && self
                .active_modal
                .as_ref()
                .is_some_and(|modal| !matches!(modal, ActiveModal::TextPrompt { .. }))
    }

    pub(crate) fn modal_focus(&self) -> &FocusHandle {
        &self.modal_focus
    }

    /// Whether a key goes to the workspace key handler: the list or the open modal holds the
    /// focus, or a control inside that modal does (after Tab). Enter and Space on such a control
    /// stay with it: they press the button, and must not also confirm the modal.
    fn key_reaches_workspace(&self, ev: &KeyDownEvent, window: &Window, cx: &App) -> bool {
        if self.focus_handle.is_focused(window) || self.modal_focus.is_focused(window) {
            return true;
        }
        let activation = matches!(ev.keystroke.key.as_str(), "enter" | "space")
            && !ev.keystroke.modifiers.modified();
        self.modal_takes_focus() && !activation && self.modal_focus.contains_focused(window, cx)
    }

    /// Trash view: the list keys of [`move_trash_selection`]; Enter restores the selected items.
    /// Delete and Shift+Delete arrive as actions (see `bind_workspace_actions`).
    fn handle_trash_key(&mut self, key: &str, mods: gpui_kit::Modifiers, cx: &mut Context<Self>) {
        if key == "enter" && !mods.modified() {
            return self.restore_selected_trash_items();
        }
        let total = self.trash_items.len();
        let moved = move_trash_selection(
            &mut self.trash_selection,
            key,
            mods.control,
            mods.shift,
            total,
        );
        if let Some(row) = moved {
            self.trash_scroll.scroll_to_item(row);
            cx.notify();
        }
    }

    /// Open With: ↑ / ↓ / Home / End move the highlight, Enter launches the highlighted app.
    /// Escape closes through `CancelOrDismiss`.
    fn handle_open_with_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        if ev.keystroke.modifiers.modified() {
            return;
        }
        let Some(ActiveModal::OpenWithPicker {
            path,
            apps,
            cursor,
            scroll,
        }) = &mut self.active_modal
        else {
            return;
        };
        let key = ev.keystroke.key.as_str();
        if key == "enter" {
            if let Some(app) = apps.get(*cursor).cloned() {
                let path = path.clone();
                self.launch_open_with_app(app, path, cx);
            }
        } else if let Some(index) = stepped_row(Some(*cursor), apps.len(), key) {
            *cursor = index;
            scroll.scroll_to_item(index);
            cx.notify();
        }
    }

    pub(super) fn handle_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.key_reaches_workspace(ev, window, cx) || self.route_key_to_modal(ev, window, cx) {
            return;
        }
        self.pending_collapse_selection = None;
        if self.active_tab().is_none()
            || self.route_key_to_special_pane(ev, window, cx)
            || self.handle_modified_key(ev, cx)
        {
            return;
        }
        self.handle_list_key(ev, window, cx);
    }

    /// Gives the key to the conflict prompt, Favorites, Open With, Settings or a pending
    /// confirmation; returns whether one took it, or another modal blocks the list.
    fn route_key_to_modal(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The conflict prompt draws over every modal, so its keys come first.
        if !self.conflict_queue.is_empty() {
            self.handle_conflict_key(ev, window, cx);
            return true;
        }
        if self.context_menu.is_some() {
            // The menu takes every key (Up/Down/Home/End/Enter act on it, the rest are
            // swallowed): nothing may reach the file list behind an open menu.
            self.handle_context_menu_key(ev, window, cx);
            return true;
        }
        if self.transfer_cursor().is_some() {
            self.handle_transfer_key(ev, cx);
            return true;
        }
        match self.active_modal {
            Some(ActiveModal::Favorites { .. }) => {
                self.handle_favorites_key(ev, window, cx);
                return true;
            }
            Some(ActiveModal::OpenWithPicker { .. }) => {
                self.handle_open_with_key(ev, cx);
                return true;
            }
            Some(ActiveModal::Settings) => {
                self.handle_settings_key(ev, cx);
                return true;
            }
            _ => {}
        }
        if ev.keystroke.key == "enter"
            && !ev.keystroke.modifiers.modified()
            && self.confirm_pending_prompt(window, cx)
        {
            return true;
        }
        self.is_modal_blocking()
    }

    /// The disk analyzer and the Trash take their own keys; a Columns folder that is loading
    /// takes none but a few. Returns whether the key was taken.
    fn route_key_to_special_pane(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        if self.is_disk_analyzer_active() {
            self.handle_disk_analyzer_key(ev, window, cx);
            return true;
        }
        if self.is_trash_active() {
            if !(mods.alt || mods.platform) {
                self.handle_trash_key(key, mods, cx);
            }
            return true;
        }
        self.blocks_key_while_columns_load(key)
    }

    /// Ctrl+Home/End, Ctrl+Shift+Up/Down, Ctrl+arrows and Ctrl+Space, Ctrl+Enter in the
    /// picker, and Space; any other key with Ctrl, Alt or Super does nothing here. Returns whether the key was taken.
    fn handle_modified_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        // Ctrl+Shift+Up/Down extends the selection to the first/last entry; Ctrl+Home/End go
        // there, and extend with Shift.
        let to_boundary = mods.control && !mods.alt && !mods.platform && !self.quicklook_open;
        if to_boundary
            && (mods.shift && matches!(key, "up" | "down") || matches!(key, "home" | "end"))
        {
            self.select_keyboard_boundary(matches!(key, "down" | "end"), mods.shift, cx);
            return true;
        }
        if to_boundary && !mods.shift && self.handle_focus_key(key, ev.is_held, cx) {
            return true;
        }
        if key == "enter" && mods.control && self.file_picker.is_some() {
            self.confirm_file_picker(cx);
            return true;
        }
        if mods.control || mods.alt || mods.platform {
            return true;
        }
        if key == "space" {
            // A held key repeats: QuickLook would flicker open and shut, loading each time.
            if !ev.is_held {
                self.toggle_quicklook(cx);
            }
            return true;
        }
        false
    }

    /// An unmodified key (Shift aside) in the list or in QuickLook.
    fn handle_list_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let shift = ev.keystroke.modifiers.shift;
        if self.quicklook_open {
            // A held K or M repeats: playback or sound would flip on every repeat.
            if ev.is_held && matches!(key, "k" | "p" | "m") {
                return;
            }
            return self.handle_quicklook_key(key, shift, window, cx);
        }
        let grid = self.active_view_mode() == Some(ViewMode::Grid);
        match key {
            "up" | "down" | "pageup" | "pagedown" if grid => {
                self.move_grid_cursor(grid_rows_for_key(key), shift, cx);
            }
            "left" | "right" if grid => {
                self.move_keyboard_cursor(if key == "left" { -1 } else { 1 }, shift, cx);
            }
            "up" | "down" => self.move_keyboard_cursor(if key == "up" { -1 } else { 1 }, shift, cx),
            "home" | "end" => self.select_keyboard_boundary(key == "end", shift, cx),
            "pageup" | "pagedown" => {
                let page = crate::ui::PAGE_STEP as isize;
                self.move_keyboard_cursor(if key == "pageup" { -page } else { page }, shift, cx);
            }
            "enter" => self.open_keyboard_selection(window, cx),
            "right" if self.columns_active() => self.open_keyboard_selection(window, cx),
            _ => self.dispatch_pane_key(ev, window, cx),
        }
    }

    /// QuickLook: ↑ / ↓ change the file, Shift scrolls a scrollable preview, PageUp / PageDown
    /// turn PDF pages.
    fn handle_quicklook_key(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match key {
            "up" | "down" | "pageup" | "pagedown" if shift && self.quicklook_preview_scrolls() => {
                self.scroll_quicklook(key, window, cx);
            }
            "up" | "down" => self.move_keyboard_cursor(if key == "up" { -1 } else { 1 }, false, cx),
            "pageup" | "pagedown" if self.pdf_has_pages() => {
                self.pdf_step_page(if key == "pageup" { -1 } else { 1 }, cx);
            }
            "enter" => self.open_keyboard_selection(window, cx),
            _ => self.dispatch_quicklook_key(key, cx),
        }
    }

    /// Enter in a confirmation: runs the permanent delete, the disk analyzer's trash or delete,
    /// the save picker's replace, or the quit after cancelling transfers. Returns whether one
    /// was pending.
    fn confirm_pending_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if matches!(
            self.active_modal,
            Some(ActiveModal::ConfirmPermanentDelete { .. })
        ) {
            self.confirm_permanent_delete(cx);
            true
        } else if matches!(self.active_modal, Some(ActiveModal::ConfirmReplace { .. })) {
            self.confirm_file_picker(cx);
            true
        } else if matches!(
            self.active_modal,
            Some(ActiveModal::ConfirmUnmountJobs { .. })
        ) {
            self.confirm_unmount_jobs(window, cx);
            true
        } else if let Some(ActiveModal::ConfirmQuitTransfers { scope, .. }) =
            self.active_modal.clone()
        {
            self.confirm_quit_transfers(scope, window, cx);
            true
        } else if self.disk_analyzer.confirm_trash.is_some() {
            self.confirm_trash_disk_node(cx);
            true
        } else {
            false
        }
    }

    fn blocks_key_while_columns_load(&self, key: &str) -> bool {
        self.columns_loading()
            && !self.quicklook_open
            && !matches!(key, "left" | "backspace" | "tab")
    }

    /// Columns view while its folder loads: the middle column is blank, but the pane still
    /// holds the previous folder's entries, which no key may select or act on.
    pub(super) fn columns_loading(&self) -> bool {
        self.columns_active() && self.active_tab().is_some_and(|tab| tab.model.pane.loading)
    }

    fn move_keyboard_cursor(&mut self, delta: isize, extend: bool, cx: &mut Context<Self>) {
        self.update_keyboard_selection(cx, |selection, total| {
            selection.move_cursor(delta, total, extend)
        });
    }

    /// Grid view: moves the cursor `rows` rows up (negative) or down, in the same column.
    fn move_grid_cursor(&mut self, rows: isize, extend: bool, cx: &mut Context<Self>) {
        let cols = self.grid_view_columns();
        let Some(target) = self
            .active_tab()
            .and_then(|tab| tab.model.pane.grid_rows_from_cursor(rows, cols))
        else {
            return;
        };
        self.update_keyboard_selection(cx, |selection, _| {
            selection.move_cursor_to(target, extend);
            Some(target)
        });
    }

    /// Ctrl+arrows move the cursor and leave the selection as it is; Ctrl+Space selects or
    /// unselects the item under the cursor. Returns whether the key was one of these.
    fn handle_focus_key(&mut self, key: &str, is_held: bool, cx: &mut Context<Self>) -> bool {
        let grid = self.active_view_mode() == Some(ViewMode::Grid);
        let step = if matches!(key, "up" | "left") { -1 } else { 1 };
        match key {
            // A held key repeats: the item would flicker in and out of the selection.
            "space" if is_held => {}
            "space" => {
                self.update_keyboard_selection(cx, |selection, _| selection.toggle_at_cursor())
            }
            "up" | "down" if grid => {
                let cols = self.grid_view_columns();
                let Some(target) = self
                    .active_tab()
                    .and_then(|tab| tab.model.pane.grid_rows_from_cursor(step, cols))
                else {
                    return true;
                };
                self.update_keyboard_selection(cx, |selection, _| {
                    selection.focus(target);
                    Some(target)
                });
            }
            "left" | "right" if !grid => return false,
            "up" | "down" | "left" | "right" => {
                self.update_keyboard_selection(cx, |selection, total| {
                    selection.move_focus(step, total)
                });
            }
            _ => return false,
        }
        true
    }

    fn select_keyboard_boundary(&mut self, to_end: bool, extend: bool, cx: &mut Context<Self>) {
        self.update_keyboard_selection(cx, |selection, total| {
            selection.select_to_boundary(to_end, total, extend)
        });
    }

    fn update_keyboard_selection(
        &mut self,
        cx: &mut Context<Self>,
        select: impl FnOnce(&mut file_manager_core::SelectionSet, usize) -> Option<usize>,
    ) {
        let grid_cols = self.grid_view_columns();
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let pane = &mut tab.model.pane;
        let total = pane.filtered_indices.len();
        let Some(idx) = select(&mut pane.selection, total) else {
            return;
        };
        pane.recompute_selection_bytes();
        tab.scroll_selection_to_item(idx, grid_cols, ScrollStrategy::Nearest);
        self.sync_preview_for_selection(cx);
        cx.notify();
    }

    /// The QuickLook preview is a PDF of more than one page.
    fn pdf_has_pages(&self) -> bool {
        matches!(self.preview_payload, PreviewPayload::Pdf { page_count, .. } if page_count > 1)
    }

    fn open_keyboard_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.active_tab().and_then(|t| {
            t.model
                .pane
                .primary_selected_entry()
                .map(|e| (e.location.clone(), e.is_dir()))
        });
        if let Some((loc, is_dir)) = target {
            self.quicklook_open = false;
            self.stop_video_playback();
            self.open_location_or_file(loc, is_dir, window, cx);
        }
    }

    fn dispatch_quicklook_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let is_pdf = matches!(self.preview_payload, PreviewPayload::Pdf { .. });
        match key {
            "+" | "=" if is_pdf => self.pdf_adjust_zoom(Self::PDF_ZOOM_STEP, cx),
            "-" if is_pdf => self.pdf_adjust_zoom(-Self::PDF_ZOOM_STEP, cx),
            "0" if is_pdf => self.pdf_set_zoom(1.0, cx),
            "k" | "p" if self.video_playback.is_some() => self.video_toggle_play(cx),
            "m" if self.video_playback.is_some() => self.video_toggle_mute(cx),
            "+" | "=" if self.video_playback.is_some() => {
                self.video_adjust_volume_step(Self::VIDEO_VOLUME_STEP, cx)
            }
            "-" if self.video_playback.is_some() => {
                self.video_adjust_volume_step(-Self::VIDEO_VOLUME_STEP, cx)
            }
            "left" | "right" => {
                let delta = if key == "left" { -1 } else { 1 };
                if self.video_playback.is_some() {
                    const SEEK_SECONDS: f64 = 5.0;
                    self.video_seek_relative(f64::from(delta) * SEEK_SECONDS, cx);
                } else if self.pdf_has_pages() {
                    self.pdf_step_page(delta, cx);
                }
            }
            _ => {}
        }
    }

    fn dispatch_pane_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev.keystroke.key.as_str() {
            "left" if self.columns_active() => self.go_up(window, cx),
            "left" => {
                let can_back = self
                    .active_tab()
                    .is_some_and(|t| t.model.pane.can_go_back());
                if can_back {
                    self.go_back(window, cx);
                } else {
                    self.go_up(window, cx);
                }
            }
            "right" => self.navigate_keyboard_right(window, cx),
            "backspace" => self.go_up(window, cx),
            // `/` cannot occur in a file name, so it never shadows type-ahead.
            // The Open/Save picker keeps its original keys (filter on Ctrl+F).
            "/" if self.file_picker.is_none() => self.focus_filter(window, cx),
            _ => self.jump_to_typed_prefix(ev, cx),
        }
    }

    fn navigate_keyboard_right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.active_tab().and_then(|t| {
            let pane = &t.model.pane;
            pane.primary_selected_entry().map(|e| {
                let is_navigable =
                    e.is_dir() || e.location.as_local_path().is_some_and(is_supported_archive);
                (e.location.clone(), e.is_dir(), is_navigable)
            })
        });
        match target {
            Some((loc, is_dir, true)) => self.open_location_or_file(loc, is_dir, window, cx),
            None => {
                let can_fwd = self
                    .active_tab()
                    .is_some_and(|t| t.model.pane.can_go_forward());
                if can_fwd {
                    self.go_forward(window, cx);
                }
            }
            _ => {}
        }
    }

    /// Type-ahead: selects the first item whose name starts with the characters typed in a
    /// quick burst.
    fn jump_to_typed_prefix(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(vis_idx) = typed_character(ev).and_then(|ch| self.extend_type_ahead(ch)) else {
            return;
        };
        let grid_cols = self.grid_view_columns();
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let pane = &mut tab.model.pane;
        pane.selection.select_only(vis_idx);
        pane.recompute_selection_bytes();
        let hit = pane.visible_entry(vis_idx).map(|e| e.location.clone());
        tab.scroll_selection_to_item(vis_idx, grid_cols, ScrollStrategy::Center);
        self.type_ahead_hit = hit;
        self.sync_preview_for_selection(cx);
        cx.notify();
    }

    /// Adds `ch` to the type-ahead text (a new text after a pause or a move away from the last
    /// hit) and returns the item it matches.
    fn extend_type_ahead(&mut self, ch: &str) -> Option<usize> {
        const TYPE_AHEAD_TIMEOUT: Duration = Duration::from_millis(750);
        let selected = self
            .active_tab()
            .and_then(|t| t.model.pane.primary_selected_entry())
            .map(|e| e.location.clone());
        if self.type_ahead_at.elapsed() > TYPE_AHEAD_TIMEOUT || selected != self.type_ahead_hit {
            self.type_ahead_buf.clear();
        }
        self.type_ahead_at = Instant::now();
        self.type_ahead_buf.push_str(ch);
        let pane = &self.active_tab()?.model.pane;
        // A character that matches nothing starts the search again, so the rest of the burst
        // is not lost to a typo.
        if let Some(vis_idx) = pane.find_type_ahead(&self.type_ahead_buf) {
            return Some(vis_idx);
        }
        let found = pane.find_type_ahead(ch);
        self.type_ahead_buf = ch.to_string();
        found
    }
}

/// The Trash list keys, as in the file list: ↑ / ↓ / PageUp / PageDown / Home / End move the
/// cursor and select its item (Shift extends the selection), Ctrl+Home / End do the same,
/// Ctrl+Shift+↑ / ↓ extend to the first / last item, Ctrl+↑ / ↓ move only the cursor and
/// Ctrl+Space selects or unselects the cursor item. The row to scroll to, if any.
pub(super) fn move_trash_selection(
    selection: &mut file_manager_core::SelectionSet,
    key: &str,
    control: bool,
    shift: bool,
    total: usize,
) -> Option<usize> {
    let step = match key {
        "up" => -1,
        "pageup" => -(crate::ui::PAGE_STEP as isize),
        "pagedown" => crate::ui::PAGE_STEP as isize,
        _ => 1,
    };
    match key {
        "up" | "down" if control && shift => {
            selection.select_to_boundary(key == "down", total, true)
        }
        "up" | "down" if control => selection.move_focus(step, total),
        "up" | "down" => selection.move_cursor(step, total, shift),
        // Ctrl+PageUp / PageDown switch tabs.
        "pageup" | "pagedown" if !control => selection.move_cursor(step, total, shift),
        "home" | "end" => selection.select_to_boundary(key == "end", total, shift),
        "space" if control => selection.toggle_at_cursor(),
        _ => None,
    }
}

/// Rows the grid cursor moves for Up, Down, PageUp or PageDown.
fn grid_rows_for_key(key: &str) -> isize {
    let rows = if key.starts_with("page") {
        crate::ui::PAGE_STEP as isize
    } else {
        1
    };
    if matches!(key, "up" | "pageup") {
        -rows
    } else {
        rows
    }
}

/// The one printable character a key typed (it may take several bytes, as é does).
fn typed_character(ev: &KeyDownEvent) -> Option<&str> {
    let ch = ev.keystroke.key_char.as_deref()?;
    let mut chars = ch.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() => Some(ch),
        _ => None,
    }
}

/// Moves `scroll` down by `dy` (up when negative), within its content.
fn scroll_down_by(scroll: &ScrollHandle, dy: Pixels) {
    let lowest = -scroll.max_offset().y;
    let mut offset = scroll.offset();
    offset.y = (offset.y - dy).max(lowest).min(px(0.));
    scroll.set_offset(offset);
}
