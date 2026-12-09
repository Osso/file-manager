//! Native drag-and-drop integration.

use super::*;

impl Workspace {
    /// The local folder row under a native drop in Details/Compact/Columns view, if any.
    fn native_drop_hovered_folder(
        &self,
        client_x: f32,
        client_y: f32,
        window: &Window,
    ) -> Option<PathBuf> {
        let tab = self.active_tab()?;
        let scale = window.scale_factor().max(1.0);
        let lx = client_x / scale;
        let ly = client_y / scale;
        let pane = &tab.model.pane;
        let view_mode = pane.view_mode.for_location(&pane.location);
        if !matches!(
            view_mode,
            ViewMode::Details | ViewMode::Compact | ViewMode::Columns
        ) {
            return None;
        }
        let state = tab.ui.scroll_handle.0.borrow();
        let b = state.base_handle.bounds();
        let bx: f32 = b.origin.x.into();
        let by: f32 = b.origin.y.into();
        let bw: f32 = b.size.width.into();
        let bh: f32 = b.size.height.into();
        let scroll_y: f32 = state.base_handle.offset().y.into();
        if !(bw > 1.0 && bh > 1.0 && lx >= bx && lx <= bx + bw && ly >= by && ly <= by + bh) {
            return None;
        }
        let row_h = if view_mode == ViewMode::Details {
            32.0
        } else {
            28.0
        };
        let content_y = ly - by - scroll_y;
        if content_y < 0.0 {
            return None;
        }
        let entry = pane.visible_entry((content_y / row_h).floor() as usize)?;
        if !entry.is_dir() {
            return None;
        }
        entry.location.as_local_path().map(Path::to_path_buf)
    }

    pub(super) fn handle_native_drop_event(
        &mut self,
        event: NativeDropEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            NativeDropEvent::Entered { .. } | NativeDropEvent::Over { .. } => {
                let next = self.active_tab().is_some();
                if self.native_drop_hover != next {
                    self.native_drop_hover = next;
                    cx.notify();
                }
            }
            NativeDropEvent::Left => {
                if std::mem::take(&mut self.native_drop_hover) {
                    cx.notify();
                }
            }
            NativeDropEvent::Dropped {
                client_x,
                client_y,
                paths,
                stage_dir,
                from_self_drag,
                ctrl_held,
            } => {
                self.native_drop_hover = false;
                cx.notify();
                if paths.is_empty() || self.active_tab().is_none() {
                    Self::cleanup_stage_dir_async(stage_dir);
                    return;
                }
                let hovered_folder = self.native_drop_hovered_folder(client_x, client_y, window);
                let pane_loc = self.active_tab().map(|t| t.model.pane.location.clone());
                match pane_loc {
                    Some(Location::Local(pane_dir)) => {
                        let dest_dir = hovered_folder.unwrap_or(pane_dir);
                        if !dest_dir.is_dir() {
                            Self::cleanup_stage_dir_async(stage_dir);
                            return;
                        }
                        let Some((kind, effective)) = resolve_native_drop_transfer(
                            paths,
                            &dest_dir,
                            from_self_drag,
                            ctrl_held,
                            stage_dir.is_some(),
                        ) else {
                            Self::cleanup_stage_dir_async(stage_dir);
                            return;
                        };
                        self.enqueue_transfer_with_cleanup(
                            kind, effective, dest_dir, stage_dir, cx,
                        );
                    }
                    _ => {
                        Self::cleanup_stage_dir_async(stage_dir);
                        self.show_toast(
                            "Open a folder pane to drop items into it.",
                            ToastKind::Info,
                            window,
                            cx,
                        );
                    }
                }
            }
        }
    }

    /// Hands off an active local file drag to Windows native OLE (`SHDoDragDrop`) the moment
    /// the pointer crosses outside File Manager's window bounds. Uses `on_drag_move` (capture phase,
    /// unbounded by element hitbox) so fast mouse movements out of the window into Chrome, Discord,
    /// Desktop, or Explorer ALWAYS trigger reliably.
    pub(super) fn handle_entries_drag_move(
        &mut self,
        ev: &DragMoveEvent<DraggedEntries>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An internal or external drag has started; preserve the multi-selection instead of
        // collapsing to the clicked row on mouse-up.
        self.pending_collapse_selection = None;

        // On Linux (Wayland), GPUI handles native external file drags directly via
        // `external_drag_payload`; only Windows hands off to Win32 OLE `SHDoDragDrop` here.
        if !cfg!(target_os = "windows") {
            return;
        }
        if self.external_ole_drag_active || !ev.event.dragging() {
            return;
        }
        let vp = window.viewport_size();
        let x: f32 = ev.event.position.x.into();
        let y: f32 = ev.event.position.y.into();
        let vw: f32 = vp.width.into();
        let vh: f32 = vp.height.into();
        let outside_window = x <= 2.0 || y <= 2.0 || x >= vw - 2.0 || y >= vh - 2.0;
        if !outside_window {
            return;
        }
        let paths = ev.drag(cx).paths.clone();
        if paths.is_empty() {
            return;
        }

        cx.stop_active_drag(window);
        let hwnd_raw = HasWindowHandle::window_handle(window)
            .ok()
            .and_then(|wh| match wh.as_raw() {
                RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
                _ => None,
            })
            .unwrap_or(0);
        self.external_ole_drag_active = true;
        cx.spawn(async move |weak, cx| {
            let outcome = start_native_file_drag(hwnd_raw, &paths);
            let _ = weak.update(cx, |this, cx| {
                this.external_ole_drag_active = false;
                this.entry_claimed_mouse_down = false;
                if matches!(outcome, Ok(NativeDragOutcome::Moved)) {
                    this.refresh_visible_panes(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
