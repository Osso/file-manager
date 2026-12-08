//! Native drag-and-drop integration.

use super::*;

impl Workspace {
    fn hit_test_native_drop_pane(
        &self,
        client_x: f32,
        client_y: f32,
        window: &Window,
    ) -> Option<(PaneSide, Option<PathBuf>)> {
        let tab = self.active_tab()?;
        let scale = window.scale_factor().max(1.0);
        let lx = client_x / scale;
        let ly = client_y / scale;

        let sides: &[PaneSide] = if tab.model.split_enabled {
            &[PaneSide::Left, PaneSide::Right]
        } else {
            &[PaneSide::Left]
        };

        let mut chosen_side: Option<PaneSide> = None;
        for &side in sides {
            let b = tab
                .pane_ui(side)
                .scroll_handle
                .0
                .borrow()
                .base_handle
                .bounds();
            let bx: f32 = b.origin.x.into();
            let by: f32 = b.origin.y.into();
            let bw: f32 = b.size.width.into();
            let bh: f32 = b.size.height.into();
            if bw > 1.0 && bh > 1.0 && lx >= bx && lx <= bx + bw && ly >= by && ly <= by + bh {
                chosen_side = Some(side);
                break;
            }
        }

        if chosen_side.is_none() && tab.model.split_enabled {
            let left_b = tab
                .pane_ui(PaneSide::Left)
                .scroll_handle
                .0
                .borrow()
                .base_handle
                .bounds();
            let right_b = tab
                .pane_ui(PaneSide::Right)
                .scroll_handle
                .0
                .borrow()
                .base_handle
                .bounds();
            let rx: f32 = right_b.origin.x.into();
            let rw: f32 = right_b.size.width.into();
            let lx_b: f32 = left_b.origin.x.into();
            let lw: f32 = left_b.size.width.into();
            if rw > 1.0 && lx >= rx {
                chosen_side = Some(PaneSide::Right);
            } else if lw > 1.0 && lx >= lx_b {
                chosen_side = Some(PaneSide::Left);
            } else {
                let win_w = self
                    .last_window_geometry
                    .as_ref()
                    .map(|g| g.width)
                    .unwrap_or(1280.0);
                let sidebar_w = if self.settings.show_sidebar {
                    256.0
                } else {
                    0.0
                };
                let inspector_w = if self.settings.show_inspector {
                    328.0
                } else {
                    0.0
                };
                let mid_x = sidebar_w + ((win_w - sidebar_w - inspector_w).max(200.0) * 0.5);
                chosen_side = Some(if lx >= mid_x {
                    PaneSide::Right
                } else {
                    PaneSide::Left
                });
            }
        }
        let side = chosen_side.unwrap_or(tab.model.active_pane);

        // If dropped directly over a local folder row in Details/Compact view, target that subfolder.
        let mut hovered_folder: Option<PathBuf> = None;
        let pane = tab.model.pane(side);
        let view_mode = pane.view_mode.for_location(&pane.location);
        if matches!(
            view_mode,
            ViewMode::Details | ViewMode::Compact | ViewMode::Columns
        ) {
            let state = tab.pane_ui(side).scroll_handle.0.borrow();
            let b = state.base_handle.bounds();
            let bx: f32 = b.origin.x.into();
            let by: f32 = b.origin.y.into();
            let bw: f32 = b.size.width.into();
            let bh: f32 = b.size.height.into();
            let scroll_y: f32 = state.base_handle.offset().y.into();
            if bw > 1.0 && bh > 1.0 && lx >= bx && lx <= bx + bw && ly >= by && ly <= by + bh {
                let row_h = if view_mode == ViewMode::Details {
                    32.0
                } else {
                    28.0
                };
                let content_y = ly - by - scroll_y;
                if content_y >= 0.0 {
                    let row_idx = (content_y / row_h).floor() as usize;
                    if let Some(entry) = pane.visible_entry(row_idx)
                        && entry.is_dir()
                        && let Some(local) = entry.location.as_local_path()
                    {
                        hovered_folder = Some(local.to_path_buf());
                    }
                }
            }
        }

        Some((side, hovered_folder))
    }

    pub(super) fn handle_native_drop_event(
        &mut self,
        event: NativeDropEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            NativeDropEvent::Entered { client_x, client_y }
            | NativeDropEvent::Over { client_x, client_y } => {
                let next = self
                    .hit_test_native_drop_pane(client_x, client_y, window)
                    .map(|(side, _)| side);
                if self.native_drop_hover_side != next {
                    self.native_drop_hover_side = next;
                    cx.notify();
                }
            }
            NativeDropEvent::Left => {
                if self.native_drop_hover_side.take().is_some() {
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
                self.native_drop_hover_side = None;
                cx.notify();
                if paths.is_empty() {
                    Self::cleanup_stage_dir_async(stage_dir);
                    return;
                }
                let Some((side, hovered_folder)) =
                    self.hit_test_native_drop_pane(client_x, client_y, window)
                else {
                    Self::cleanup_stage_dir_async(stage_dir);
                    return;
                };
                let pane_loc = self
                    .active_tab()
                    .map(|t| t.model.pane(side).location.clone());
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
