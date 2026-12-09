//! GPUI workspace layout and rendering.

use super::*;

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for stale in self.stale_gpu_images.drain(..) {
            let _ = window.drop_image(stale);
        }
        self.capture_window_geometry(window, Some(cx));
        self.sync_window_title(window);
        self.sync_columns();
        let p = self.palette();
        let is_split = self.active_tab().is_some_and(|t| t.model.split_enabled);

        let main_panes = if is_split {
            h_resizable("dual-pane-split")
                .with_handle_appearance(crisp_resize_handle_appearance(p))
                .child(resizable_panel().child(render_pane(self, PaneSide::Left, true, cx)))
                .child(resizable_panel().child(render_pane(self, PaneSide::Right, true, cx)))
                .into_any_element()
        } else {
            render_pane(self, PaneSide::Left, false, cx).into_any_element()
        };

        let center_and_inspector = if self.settings.show_inspector {
            h_resizable("center-inspector-split")
                .with_handle_appearance(crisp_resize_handle_appearance(p))
                .child(resizable_panel().child(main_panes))
                .child(
                    resizable_panel()
                        .size(px(328.))
                        .size_range(px(260.)..px(500.))
                        .fixed()
                        .child(render_inspector(self, cx)),
                )
                .into_any_element()
        } else {
            main_panes
        };

        let body = if self.settings.show_sidebar {
            h_resizable("sidebar-main-split")
                .with_handle_appearance(crisp_resize_handle_appearance(p))
                .child(
                    resizable_panel()
                        .size(px(256.))
                        .size_range(px(200.)..px(380.))
                        .fixed()
                        .child(render_sidebar(self, cx)),
                )
                .child(resizable_panel().child(center_and_inspector))
                .into_any_element()
        } else {
            center_and_inspector
        };

        let quicklook_entry = if self.quicklook_open {
            self.active_tab()
                .and_then(|t| t.model.active_pane_ref().primary_selected_entry())
                .cloned()
        } else {
            None
        };
        let quicklook_payload = self.preview_payload.clone();
        let has_transfers = !self.transfers.is_empty();

        v_flex()
            .id("file-manager-workspace")
            .key_context("FileManagerWorkspace")
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .bg(p.window_bg())
            .text_color(solid(p.text_primary))
            .when_some(
                self.settings
                    .font_family
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
                |el, font| el.font_family(SharedString::from(font.to_string())),
            )
            .overflow_hidden()
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_drag_move::<DraggedEntries>(cx.listener(Self::handle_entries_drag_move))
            .on_drag_move::<DraggedArchiveEntries>(cx.listener(|this, _, _, _| {
                this.pending_collapse_selection = None;
            }))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    if !window.default_prevented()
                        && !this.is_modal_blocking()
                        && let Some(side) = this.active_tab().map(|t| t.model.active_pane)
                    {
                        this.go_back(side, window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    if !window.default_prevented()
                        && !this.is_modal_blocking()
                        && let Some(side) = this.active_tab().map(|t| t.model.active_pane)
                    {
                        this.go_forward(side, window, cx);
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                if !this.settings.show_tabs {
                    this.settings.show_tabs = true;
                    let _ = this.settings.save();
                }
                this.open_new_tab(Location::Home, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let idx = this.active_tab_index;
                this.close_tab_at(idx, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                if !this.tabs.is_empty() {
                    let next = (this.active_tab_index + 1) % this.tabs.len();
                    this.select_tab(next, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PrevTab, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                if !this.tabs.is_empty() {
                    let prev = if this.active_tab_index == 0 {
                        this.tabs.len() - 1
                    } else {
                        this.active_tab_index - 1
                    };
                    this.select_tab(prev, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSplitPane, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                this.toggle_split_active_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchActivePane, _, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                if let Some(tab) = this.active_tab_mut()
                    && tab.model.split_enabled
                {
                    tab.model.active_pane = tab.model.active_pane.opposite();
                    this.sync_preview_for_selection(cx);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &FocusAddressBar, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let side = this
                    .active_tab()
                    .map(|t| t.model.active_pane)
                    .unwrap_or(PaneSide::Left);
                this.begin_edit_address(side, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoBack, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let side = this
                    .active_tab()
                    .map(|t| t.model.active_pane)
                    .unwrap_or(PaneSide::Left);
                this.go_back(side, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoForward, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let side = this
                    .active_tab()
                    .map(|t| t.model.active_pane)
                    .unwrap_or(PaneSide::Left);
                this.go_forward(side, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoUp, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let side = this
                    .active_tab()
                    .map(|t| t.model.active_pane)
                    .unwrap_or(PaneSide::Left);
                this.go_up(side, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RefreshPane, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let side = this
                    .active_tab()
                    .map(|t| t.model.active_pane)
                    .unwrap_or(PaneSide::Left);
                this.refresh_pane(side, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFavorites, window, cx| {
                this.open_favorites(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenGlobalSearch, window, cx| {
                if this.active_modal.is_some() || !this.conflict_queue.is_empty() {
                    return;
                }
                if this.global_search.is_some() {
                    this.close_global_search(window, cx);
                } else {
                    this.open_global_search(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenCommandPalette, window, cx| {
                if this.active_modal.is_some() || !this.conflict_queue.is_empty() {
                    return;
                }
                if this.command_palette.is_some() {
                    this.close_command_palette(window, cx);
                } else {
                    this.open_command_palette(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenBulkRename, window, cx| {
                if this.active_modal.is_some() || !this.conflict_queue.is_empty() {
                    return;
                }
                if this.bulk_rename.is_some() {
                    this.close_bulk_rename(window, cx);
                } else {
                    let side = this
                        .active_tab()
                        .map(|t| t.model.active_pane)
                        .unwrap_or(PaneSide::Left);
                    this.open_bulk_rename_for_pane(side, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                this.toggle_sidebar(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleInspector, _, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                this.toggle_inspector(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleHiddenFiles, _, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let side = this
                    .active_tab()
                    .map(|t| t.model.active_pane)
                    .unwrap_or(PaneSide::Left);
                this.toggle_hidden_for_pane(side, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectAllItems, _, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                if let Some(tab) = this.active_tab_mut() {
                    let pane = tab.model.active_pane_mut();
                    let total = pane.filtered_indices.len();
                    pane.selection.select_all(total);
                    pane.recompute_selection_bytes();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &CopySelected, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let side = this
                    .active_tab()
                    .map(|t| t.model.active_pane)
                    .unwrap_or(PaneSide::Left);
                this.copy_or_cut_selected(side, false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CutSelected, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let side = this
                    .active_tab()
                    .map(|t| t.model.active_pane)
                    .unwrap_or(PaneSide::Left);
                this.copy_or_cut_selected(side, true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PasteItems, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let dir = this.active_tab().and_then(|t| {
                    t.model
                        .active_pane_ref()
                        .location
                        .as_local_path()
                        .map(|p| p.to_path_buf())
                });
                if let Some(dest) = dir {
                    this.paste_clipboard_into(dest, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &UndoActionCmd, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                this.undo_last_action(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RedoActionCmd, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                this.redo_last_action(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CreateNewFolder, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let loc_info = this.active_tab().map(|t| {
                    let side = t.model.active_pane;
                    (side, t.model.pane(side).location.clone())
                });
                match loc_info {
                    Some((side, Location::Local(dir))) => {
                        this.open_new_folder_prompt(side, dir, window, cx);
                    }
                    _ => {}
                }
            }))
            .on_action(cx.listener(|this, _: &RenameSelected, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let info = this.active_tab().and_then(|t| {
                    let side = t.model.active_pane;
                    let entry = t.model.pane(side).primary_selected_entry()?;
                    Some((side, entry.location.clone(), entry.name.clone()))
                });
                match info {
                    Some((side, Location::Local(path), name)) => {
                        this.open_rename_prompt(side, path, name, window, cx);
                    }
                    _ => {}
                }
            }))
            .on_action(cx.listener(|this, _: &DeleteToTrash, window, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let side = this
                    .active_tab()
                    .map(|t| t.model.active_pane)
                    .unwrap_or(PaneSide::Left);
                if this
                    .active_tab()
                    .is_some_and(|t| t.model.pane(side).location == Location::DiskAnalyzer)
                {
                    if let Some(nid) = this.disk_analyzer.selected_node {
                        this.prompt_trash_disk_node(nid, cx);
                    }
                    return;
                }
                this.trash_selected(side, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeletePermanent, _, cx| {
                if this.is_modal_blocking() {
                    return;
                }
                let side = this
                    .active_tab()
                    .map(|t| t.model.active_pane)
                    .unwrap_or(PaneSide::Left);
                if this
                    .active_tab()
                    .is_some_and(|t| t.model.pane(side).location == Location::DiskAnalyzer)
                {
                    if let Some(nid) = this.disk_analyzer.selected_node {
                        this.prompt_permanent_delete_disk_node(nid, cx);
                    }
                    return;
                }
                this.prompt_permanent_delete(side, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.open_settings_modal(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CancelOrDismiss, window, cx| {
                if this.context_menu.is_some() {
                    this.dismiss_context_menu(cx);
                } else if this.disk_analyzer.confirm_trash.is_some() {
                    this.cancel_trash_disk_node(cx);
                } else if this.command_palette.is_some() {
                    this.close_command_palette(window, cx);
                } else if this.bulk_rename.is_some() {
                    this.close_bulk_rename(window, cx);
                } else if this.global_search.is_some() {
                    this.close_global_search(window, cx);
                } else if this.quicklook_open {
                    this.close_quicklook(cx);
                    this.focus_handle.focus(window, cx);
                } else if this.active_modal.is_some() {
                    this.close_modal(cx);
                    this.focus_handle.focus(window, cx);
                } else if let Some(tab) = this.active_tab() {
                    let tab_id = tab.model.id;
                    let side = tab.model.active_pane;
                    if tab.pane_ui(side).editing_address {
                        this.cancel_address_edit(tab_id, side, window, cx);
                        this.focus_handle.focus(window, cx);
                    } else if !tab.model.pane(side).quick_filter.is_empty()
                        // An open, empty filter box closes too (the picker's always shows).
                        || (tab.pane_ui(side).filter_open && this.file_picker.is_none())
                    {
                        this.clear_pane_filter(side, window, cx);
                        this.focus_handle.focus(window, cx);
                    } else if this.file_picker.is_some() {
                        this.cancel_file_picker();
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                this.request_app_quit(Some(window), cx);
            }))
            // Top 40px frameless header
            .child(render_header(self, window, cx))
            // Navigation toolbar of the active pane, full width above the sidebar
            .child(render_pane_toolbar(self, cx))
            // Edge-to-edge split body
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(body),
            )
            // Optional XDG File Picker action bar (--file-picker / --save-picker / --directory)
            .when_some(self.file_picker.as_ref(), |el, picker| {
                let confirm_label: &'static str = if picker.options.save {
                    "Save"
                } else if picker.options.directory {
                    "Select Folder"
                } else {
                    "Open"
                };
                let title_hint: SharedString = picker
                    .options
                    .title
                    .clone()
                    .unwrap_or_else(|| {
                        if picker.options.save {
                            "Save File".to_string()
                        } else if picker.options.directory {
                            "Choose Folder".to_string()
                        } else if picker.options.multiple {
                            "Choose Files".to_string()
                        } else {
                            "Choose File".to_string()
                        }
                    })
                    .into();
                el.child(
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
                        .when_some(picker.save_input.as_ref(), |bar, inp| {
                            bar.child(
                                div()
                                    .flex_1()
                                    .max_w(px(420.))
                                    .h(px(30.))
                                    .px_2()
                                    .rounded(px(RADIUS_ROW))
                                    .bg(solid(p.bg_base))
                                    .border_1()
                                    .border_color(solid(p.border))
                                    .child(
                                        Input::new(inp).with_size(Size::Small).appearance(false),
                                    ),
                            )
                        })
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    Button::new("picker-cancel")
                                        .with_size(Size::Small)
                                        .label("Cancel")
                                        .on_click(cx.listener(|this, _, _, _| {
                                            this.cancel_file_picker();
                                        })),
                                )
                                .child(
                                    Button::new("picker-confirm")
                                        .with_size(Size::Small)
                                        .primary()
                                        .label(confirm_label)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.confirm_file_picker(window, cx);
                                        })),
                                ),
                        ),
                )
            })
            // Bottom-right floating transfer queue drawer
            .when(has_transfers, |el| {
                el.child(render_transfer_drawer(self, cx))
            })
            // Subtle bottom-right toast banner (lifted above transfer drawer when visible)
            .when_some(self.toast.clone(), |el, toast| {
                let dot_hex = match toast.kind {
                    ToastKind::Info => p.status_info,
                    ToastKind::Success => p.status_success,
                    ToastKind::Error => p.status_error,
                };
                el.child(
                    h_flex()
                        .id("toast-banner")
                        .absolute()
                        .right(px(16.))
                        .bottom(if has_transfers { px(16.) } else { px(34.) })
                        .px_3()
                        .py_2()
                        .gap_2()
                        .items_center()
                        .rounded(px(RADIUS_ROW))
                        .cursor_pointer()
                        .bg(solid(p.bg_elevated))
                        .border_1()
                        .border_color(solid(p.border))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toast = None;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .w(px(6.))
                                .h(px(6.))
                                .rounded(px(999.))
                                .bg(solid(dot_hex)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(solid(p.text_primary))
                                .child(toast.message),
                        ),
                )
            })
            // Floating context menu overlay
            .when_some(self.context_menu.clone(), |el, menu| {
                el.child(render_context_menu(self, &menu, window, cx))
            })
            // QuickLook Spacebar modal overlay
            .when_some(quicklook_entry, |el, entry| {
                el.child(render_quicklook_modal(self, &entry, &quicklook_payload, cx))
            })
            // Global Search overlay (Ctrl+K)
            .when_some(self.global_search.as_ref(), |el, gs| {
                el.child(render_global_search_modal(self, gs, cx))
            })
            // Bulk Rename overlay (Ctrl+Shift+R)
            .when_some(self.bulk_rename.as_ref(), |el, br| {
                el.child(render_bulk_rename_modal(self, br, cx))
            })
            // Command Palette overlay (Ctrl+Shift+P)
            .when_some(self.command_palette.as_ref(), |el, cp| {
                el.child(render_command_palette_modal(self, cp, cx))
            })
            // Active modal overlay (Settings / Prompts / Confirmations)
            .when_some(self.active_modal.clone(), |el, modal| {
                el.child(render_active_modal(self, &modal, cx))
            })
            // Highest-priority Conflict Resolution modal
            .when_some(self.conflict_queue.front(), |el, prompt| {
                el.child(render_conflict_modal(self, prompt, cx))
            })
    }
}
