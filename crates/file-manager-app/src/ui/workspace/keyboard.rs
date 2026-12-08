//! Workspace keyboard shortcuts.

use super::*;

impl Workspace {
    pub(super) fn handle_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_modal_blocking() || !self.focus_handle.is_focused(window) {
            return;
        }
        self.pending_collapse_selection = None;
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;

        let Some(side) = self.active_tab().map(|t| t.model.active_pane) else {
            return;
        };
        if self.columns_active(side)
            && self
                .active_tab()
                .is_some_and(|tab| tab.model.pane(side).loading)
            && !self.quicklook_open
            && !matches!(key, "left" | "backspace" | "tab")
        {
            return;
        }

        // Ctrl+Shift+Up / Ctrl+Shift+Down: select all items from current selection to top/bottom.
        if mods.control
            && mods.shift
            && !mods.alt
            && !mods.platform
            && !self.quicklook_open
            && matches!(key, "up" | "down")
        {
            let to_end = key == "down";
            let moved = if let Some(tab) = self.active_tab_mut() {
                let pane = tab.model.pane_mut(side);
                let total = pane.filtered_indices.len();
                if let Some(idx) = pane.selection.select_to_boundary(to_end, total, true) {
                    pane.recompute_selection_bytes();
                    let scroll_idx = match pane.view_mode {
                        ViewMode::Grid => {
                            let cols = if tab.model.split_enabled { 4 } else { 6 };
                            idx / cols
                        }
                        _ => idx,
                    };
                    tab.pane_ui(side)
                        .scroll_handle
                        .scroll_to_item(scroll_idx, ScrollStrategy::Nearest);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if moved {
                self.sync_preview_for_selection(cx);
                cx.notify();
            }
            return;
        }

        if mods.control || mods.alt || mods.platform {
            return;
        }

        // Space toggles QuickLook when the file list has focus (never while editing inputs).
        if key == "space" {
            self.toggle_quicklook(cx);
            return;
        }

        match key {
            "up" | "down" => {
                let delta = if key == "up" { -1 } else { 1 };
                let extend = mods.shift && !self.quicklook_open;
                let moved = if let Some(tab) = self.active_tab_mut() {
                    let pane = tab.model.pane_mut(side);
                    let total = pane.filtered_indices.len();
                    if let Some(idx) = pane.selection.move_cursor(delta, total, extend) {
                        pane.recompute_selection_bytes();
                        let scroll_idx = match pane.view_mode {
                            ViewMode::Grid => {
                                let cols = if tab.model.split_enabled { 4 } else { 6 };
                                idx / cols
                            }
                            _ => idx,
                        };
                        tab.pane_ui(side)
                            .scroll_handle
                            .scroll_to_item(scroll_idx, ScrollStrategy::Nearest);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if moved {
                    self.sync_preview_for_selection(cx);
                    cx.notify();
                }
            }
            "home" | "end" if !self.quicklook_open => {
                let to_end = key == "end";
                let extend = mods.shift;
                let moved = if let Some(tab) = self.active_tab_mut() {
                    let pane = tab.model.pane_mut(side);
                    let total = pane.filtered_indices.len();
                    if let Some(idx) = pane.selection.select_to_boundary(to_end, total, extend) {
                        pane.recompute_selection_bytes();
                        let scroll_idx = match pane.view_mode {
                            ViewMode::Grid => {
                                let cols = if tab.model.split_enabled { 4 } else { 6 };
                                idx / cols
                            }
                            _ => idx,
                        };
                        tab.pane_ui(side)
                            .scroll_handle
                            .scroll_to_item(scroll_idx, ScrollStrategy::Nearest);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if moved {
                    self.sync_preview_for_selection(cx);
                    cx.notify();
                }
            }
            "pageup" | "pagedown" => {
                let delta = if key == "pageup" { -1 } else { 1 };
                if self.quicklook_open {
                    if matches!(
                        self.preview_payload,
                        PreviewPayload::Pdf { page_count, .. } if page_count > 1
                    ) {
                        self.pdf_step_page(delta, cx);
                    }
                } else {
                    let extend = mods.shift;
                    let moved = if let Some(tab) = self.active_tab_mut() {
                        let pane = tab.model.pane_mut(side);
                        let total = pane.filtered_indices.len();
                        if let Some(idx) =
                            pane.selection
                                .move_cursor((delta as isize) * 15, total, extend)
                        {
                            pane.recompute_selection_bytes();
                            let scroll_idx = match pane.view_mode {
                                ViewMode::Grid => {
                                    let cols = if tab.model.split_enabled { 4 } else { 6 };
                                    idx / cols
                                }
                                _ => idx,
                            };
                            tab.pane_ui(side)
                                .scroll_handle
                                .scroll_to_item(scroll_idx, ScrollStrategy::Nearest);
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if moved {
                        self.sync_preview_for_selection(cx);
                        cx.notify();
                    }
                }
            }
            "enter" | "right"
                if key == "enter" || (!self.quicklook_open && self.columns_active(side)) =>
            {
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
            "k" | "p" if self.quicklook_open && self.video_playback.is_some() => {
                self.video_toggle_play(cx);
            }
            "m" if self.quicklook_open && self.video_playback.is_some() => {
                self.video_toggle_mute(cx);
            }
            "left" if self.quicklook_open => {
                if self.video_playback.is_some() {
                    self.video_seek_relative(-5.0, cx);
                } else if matches!(
                    self.preview_payload,
                    PreviewPayload::Pdf { page_count, .. } if page_count > 1
                ) {
                    self.pdf_step_page(-1, cx);
                }
            }
            "right" if self.quicklook_open => {
                if self.video_playback.is_some() {
                    self.video_seek_relative(5.0, cx);
                } else if matches!(
                    self.preview_payload,
                    PreviewPayload::Pdf { page_count, .. } if page_count > 1
                ) {
                    self.pdf_step_page(1, cx);
                }
            }
            "left" if !self.quicklook_open && self.columns_active(side) => {
                self.go_up(side, window, cx);
            }
            "left" if !self.quicklook_open => {
                let can_back = self
                    .active_tab()
                    .is_some_and(|t| t.model.pane(side).can_go_back());
                if can_back {
                    self.go_back(side, window, cx);
                } else {
                    self.go_up(side, window, cx);
                }
            }
            "right" if !self.quicklook_open => {
                let target = self.active_tab().and_then(|t| {
                    let pane = t.model.pane(side);
                    pane.primary_selected_entry().map(|e| {
                        let is_navigable = e.is_dir()
                            || e.location.as_local_path().is_some_and(is_supported_archive);
                        (e.location.clone(), e.is_dir(), is_navigable)
                    })
                });
                match target {
                    Some((loc, is_dir, true)) => {
                        self.open_location_or_file(loc, is_dir, window, cx);
                    }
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
            "backspace" if !self.quicklook_open => {
                self.go_up(side, window, cx);
            }
            "tab" if !self.quicklook_open => {
                if let Some(tab) = self.active_tab_mut()
                    && tab.model.split_enabled
                {
                    tab.model.active_pane = tab.model.active_pane.opposite();
                    self.sync_preview_for_selection(cx);
                    cx.notify();
                }
            }
            _ if !self.quicklook_open => {
                if let Some(ch) = ev.keystroke.key_char.as_deref()
                    && ch.len() == 1
                    && !ch.chars().all(|c| c.is_control())
                {
                    if self.type_ahead_at.elapsed() > Duration::from_millis(750) {
                        self.type_ahead_buf.clear();
                    }
                    self.type_ahead_at = Instant::now();
                    self.type_ahead_buf.push_str(ch);
                    let prefix = self.type_ahead_buf.clone();

                    let jumped = if let Some(tab) = self.active_tab_mut() {
                        let pane = tab.model.pane_mut(side);
                        if let Some(vis_idx) = pane.find_type_ahead(&prefix) {
                            pane.selection.select_only(vis_idx);
                            pane.recompute_selection_bytes();
                            let scroll_idx = match pane.view_mode {
                                ViewMode::Grid => {
                                    let cols = if tab.model.split_enabled { 4 } else { 6 };
                                    vis_idx / cols
                                }
                                _ => vis_idx,
                            };
                            tab.pane_ui(side)
                                .scroll_handle
                                .scroll_to_item(scroll_idx, ScrollStrategy::Center);
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if jumped {
                        self.sync_preview_for_selection(cx);
                        cx.notify();
                    }
                }
            }
            _ => {}
        }
    }
}
