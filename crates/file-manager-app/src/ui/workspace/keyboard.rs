//! Workspace keyboard shortcuts.

use super::*;

impl Workspace {
    pub(super) fn handle_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus_handle.is_focused(window) {
            return;
        }
        if matches!(self.active_modal, Some(ActiveModal::Favorites)) {
            self.handle_favorites_key(ev, window, cx);
            return;
        }
        if self.is_modal_blocking() {
            return;
        }
        self.pending_collapse_selection = None;
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        let Some(side) = self.active_tab().map(|t| t.model.active_pane) else {
            return;
        };
        if self.blocks_key_while_columns_load(side, key) {
            return;
        }

        // Ctrl+Shift+Up/Down extends selection to the first/last entry.
        let extend_to_boundary = mods.control && mods.shift && !mods.alt && !mods.platform;
        if extend_to_boundary && !self.quicklook_open && matches!(key, "up" | "down") {
            self.select_keyboard_boundary(side, key == "down", true, cx);
            return;
        }
        if key == "enter" && mods.control && self.file_picker.is_some() {
            self.confirm_file_picker(window, cx);
            return;
        }
        if mods.control || mods.alt || mods.platform {
            return;
        }
        if key == "space" {
            self.toggle_quicklook(cx);
            return;
        }

        match key {
            "up" | "down" => {
                let delta = if key == "up" { -1 } else { 1 };
                let extend = mods.shift && !self.quicklook_open;
                self.move_keyboard_cursor(side, delta, extend, cx);
            }
            "home" | "end" if !self.quicklook_open => {
                self.select_keyboard_boundary(side, key == "end", mods.shift, cx);
            }
            "pageup" | "pagedown" => {
                let delta = if key == "pageup" { -1 } else { 1 };
                self.step_keyboard_page(side, delta, mods.shift, cx);
            }
            "enter" => self.open_keyboard_selection(side, window, cx),
            "right" if !self.quicklook_open && self.columns_active(side) => {
                self.open_keyboard_selection(side, window, cx);
            }
            _ if self.quicklook_open => self.dispatch_quicklook_key(key, cx),
            _ => self.dispatch_pane_key(side, ev, window, cx),
        }
    }

    fn blocks_key_while_columns_load(&self, side: PaneSide, key: &str) -> bool {
        let loading = self.columns_active(side)
            && self
                .active_tab()
                .is_some_and(|tab| tab.model.pane(side).loading);
        loading && !self.quicklook_open && !matches!(key, "left" | "backspace" | "tab")
    }

    fn move_keyboard_cursor(
        &mut self,
        side: PaneSide,
        delta: isize,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        self.update_keyboard_selection(side, cx, |selection, total| {
            selection.move_cursor(delta, total, extend)
        });
    }

    fn select_keyboard_boundary(
        &mut self,
        side: PaneSide,
        to_end: bool,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        self.update_keyboard_selection(side, cx, |selection, total| {
            selection.select_to_boundary(to_end, total, extend)
        });
    }

    fn update_keyboard_selection(
        &mut self,
        side: PaneSide,
        cx: &mut Context<Self>,
        select: impl FnOnce(&mut file_manager_core::SelectionSet, usize) -> Option<usize>,
    ) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let pane = tab.model.pane_mut(side);
        let total = pane.filtered_indices.len();
        let Some(idx) = select(&mut pane.selection, total) else {
            return;
        };
        pane.recompute_selection_bytes();
        tab.scroll_selection_to_item(side, idx, ScrollStrategy::Nearest);
        self.sync_preview_for_selection(cx);
        cx.notify();
    }

    fn step_keyboard_page(
        &mut self,
        side: PaneSide,
        delta: i32,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        if self.quicklook_open {
            if matches!(self.preview_payload, PreviewPayload::Pdf { page_count, .. } if page_count > 1)
            {
                self.pdf_step_page(delta, cx);
            }
        } else {
            const PAGE_STEP: isize = 15;
            self.move_keyboard_cursor(side, (delta as isize) * PAGE_STEP, extend, cx);
        }
    }

    fn open_keyboard_selection(
        &mut self,
        side: PaneSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.active_tab().and_then(|t| {
            t.model
                .pane(side)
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
        match key {
            "k" | "p" if self.video_playback.is_some() => self.video_toggle_play(cx),
            "m" if self.video_playback.is_some() => self.video_toggle_mute(cx),
            "left" | "right" => {
                let delta = if key == "left" { -1 } else { 1 };
                if self.video_playback.is_some() {
                    const SEEK_SECONDS: f64 = 5.0;
                    self.video_seek_relative(f64::from(delta) * SEEK_SECONDS, cx);
                } else if matches!(self.preview_payload, PreviewPayload::Pdf { page_count, .. } if page_count > 1)
                {
                    self.pdf_step_page(delta, cx);
                }
            }
            _ => {}
        }
    }

    fn dispatch_pane_key(
        &mut self,
        side: PaneSide,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev.keystroke.key.as_str() {
            "left" if self.columns_active(side) => self.go_up(side, window, cx),
            "left" => {
                let can_back = self
                    .active_tab()
                    .is_some_and(|t| t.model.pane(side).can_go_back());
                if can_back {
                    self.go_back(side, window, cx);
                } else {
                    self.go_up(side, window, cx);
                }
            }
            "right" => self.navigate_keyboard_right(side, window, cx),
            "backspace" => self.go_up(side, window, cx),
            // `/` cannot occur in a file name, so it never shadows type-ahead.
            // The Open/Save picker keeps its original keys (filter on Ctrl+F).
            "/" if self.file_picker.is_none() => self.focus_filter(side, window, cx),
            "tab" => {
                if let Some(tab) = self.active_tab_mut()
                    && tab.model.split_enabled
                {
                    tab.model.active_pane = tab.model.active_pane.opposite();
                    self.sync_preview_for_selection(cx);
                    cx.notify();
                }
            }
            _ => self.jump_to_typed_prefix(side, ev, cx),
        }
    }

    fn navigate_keyboard_right(
        &mut self,
        side: PaneSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.active_tab().and_then(|t| {
            let pane = t.model.pane(side);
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
                    .is_some_and(|t| t.model.pane(side).can_go_forward());
                if can_fwd {
                    self.go_forward(side, window, cx);
                }
            }
            _ => {}
        }
    }

    fn jump_to_typed_prefix(&mut self, side: PaneSide, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(ch) = ev.keystroke.key_char.as_deref() else {
            return;
        };
        if ch.len() != 1 || ch.chars().all(|c| c.is_control()) {
            return;
        }
        const TYPE_AHEAD_TIMEOUT: Duration = Duration::from_millis(750);
        if self.type_ahead_at.elapsed() > TYPE_AHEAD_TIMEOUT {
            self.type_ahead_buf.clear();
        }
        self.type_ahead_at = Instant::now();
        self.type_ahead_buf.push_str(ch);
        let prefix = self.type_ahead_buf.clone();
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let pane = tab.model.pane_mut(side);
        let Some(vis_idx) = pane.find_type_ahead(&prefix) else {
            return;
        };
        pane.selection.select_only(vis_idx);
        pane.recompute_selection_bytes();
        tab.scroll_selection_to_item(side, vis_idx, ScrollStrategy::Center);
        self.sync_preview_for_selection(cx);
        cx.notify();
    }
}
