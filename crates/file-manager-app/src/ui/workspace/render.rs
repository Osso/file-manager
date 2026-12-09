//! GPUI workspace layout and rendering.

use super::*;
use gpui_kit::component::ActiveTheme as _;

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for stale in self.stale_gpu_images.drain(..) {
            let _ = window.drop_image(stale);
        }
        self.capture_window_geometry(window, Some(cx));
        self.sync_window_title(window);
        self.sync_columns();
        let p = self.palette();
        let main_pane = render_pane(self, cx).into_any_element();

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
                .child(resizable_panel().child(main_pane))
                .into_any_element()
        } else {
            main_pane
        };

        let quicklook_entry = if self.quicklook_open {
            self.active_tab()
                .and_then(|t| t.model.pane.primary_selected_entry())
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
                        && this.active_tab().is_some()
                    {
                        this.go_back(window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    if !window.default_prevented()
                        && !this.is_modal_blocking()
                        && this.active_tab().is_some()
                    {
                        this.go_forward(window, cx);
                    }
                }),
            )
            .on_action(unblocked::<NewTab>(cx, |this, window, cx| {
                if !this.settings.show_tabs {
                    this.settings.show_tabs = true;
                    let _ = this.settings.save();
                }
                this.open_new_tab(Location::home(), window, cx);
            }))
            .on_action(unblocked::<CloseTab>(cx, |this, window, cx| {
                this.close_tab_at(this.active_tab_index, window, cx);
            }))
            .on_action(unblocked::<NextTab>(cx, |this, window, cx| {
                if !this.tabs.is_empty() {
                    let next = (this.active_tab_index + 1) % this.tabs.len();
                    this.select_tab(next, window, cx);
                }
            }))
            .on_action(unblocked::<PrevTab>(cx, |this, window, cx| {
                if !this.tabs.is_empty() {
                    let len = this.tabs.len();
                    this.select_tab((this.active_tab_index + len - 1) % len, window, cx);
                }
            }))
            .on_action(unblocked::<FocusAddressBar>(cx, Self::begin_edit_address))
            .on_action(unblocked::<GoBack>(cx, Self::go_back))
            .on_action(unblocked::<GoForward>(cx, Self::go_forward))
            .on_action(unblocked::<GoUp>(cx, Self::go_up))
            .on_action(unblocked::<RefreshPane>(cx, Self::refresh_pane))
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
                    this.open_bulk_rename_for_pane(window, cx);
                }
            }))
            .on_action(unblocked::<ToggleSidebar>(cx, |this, _, cx| {
                this.toggle_sidebar(cx)
            }))
            .on_action(unblocked::<ToggleHiddenFiles>(cx, |this, _, cx| {
                this.toggle_hidden_for_pane(cx)
            }))
            .on_action(unblocked::<SelectAllItems>(cx, |this, _, cx| {
                if let Some(tab) = this.active_tab_mut() {
                    let pane = &mut tab.model.pane;
                    let total = pane.filtered_indices.len();
                    pane.selection.select_all(total);
                    pane.recompute_selection_bytes();
                    cx.notify();
                }
            }))
            .on_action(unblocked::<CopySelected>(cx, |this, window, cx| {
                this.copy_or_cut_selected(false, window, cx)
            }))
            .on_action(unblocked::<CutSelected>(cx, |this, window, cx| {
                this.copy_or_cut_selected(true, window, cx)
            }))
            .on_action(unblocked::<PasteItems>(cx, |this, window, cx| {
                let dir = this.active_tab().and_then(|t| {
                    t.model
                        .pane
                        .location
                        .as_local_path()
                        .map(|p| p.to_path_buf())
                });
                if let Some(dest) = dir {
                    this.paste_clipboard_into(dest, window, cx);
                }
            }))
            .on_action(unblocked::<UndoActionCmd>(cx, Self::undo_last_action))
            .on_action(unblocked::<RedoActionCmd>(cx, Self::redo_last_action))
            .on_action(unblocked::<CreateNewFolder>(cx, |this, window, cx| {
                let loc_info = this.active_tab().map(|t| t.model.pane.location.clone());
                if let Some(Location::Local(dir)) = loc_info {
                    this.open_new_folder_prompt(dir, window, cx);
                }
            }))
            .on_action(unblocked::<RenameSelected>(cx, |this, window, cx| {
                let info = this.active_tab().and_then(|t| {
                    let entry = t.model.pane.primary_selected_entry()?;
                    Some((entry.location.clone(), entry.name.clone()))
                });
                if let Some((Location::Local(path), name)) = info {
                    this.open_rename_prompt(path, name, window, cx);
                }
            }))
            .on_action(unblocked::<DeleteToTrash>(cx, |this, window, cx| {
                if this.is_disk_analyzer_active() {
                    if let Some(nid) = this.disk_analyzer.selected_node {
                        this.prompt_trash_disk_node(nid, cx);
                    }
                } else {
                    this.trash_selected(window, cx);
                }
            }))
            .on_action(unblocked::<DeletePermanent>(cx, |this, _, cx| {
                if this.is_disk_analyzer_active() {
                    if let Some(nid) = this.disk_analyzer.selected_node {
                        this.prompt_permanent_delete_disk_node(nid, cx);
                    }
                } else {
                    this.prompt_permanent_delete(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                this.open_settings_modal(cx);
            }))
            .on_action(cx.listener(|this, _: &CancelOrDismiss, window, cx| {
                if this.context_menu.is_some() {
                    this.dismiss_context_menu(cx);
                } else if !this.conflict_queue.is_empty() {
                    this.resolve_active_conflict(ConflictResolution::Cancel, cx);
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
                    if tab.ui.editing_address {
                        this.cancel_address_edit(tab_id, window, cx);
                        this.focus_handle.focus(window, cx);
                    } else if !tab.model.pane.quick_filter.is_empty()
                        // An open, empty filter box closes too (the picker's always shows).
                        || (tab.ui.filter_open && this.file_picker.is_none())
                    {
                        this.clear_pane_filter(window, cx);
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
            // Navigation toolbar, full width above the sidebar
            .child(render_pane_toolbar(self, cx))
            // Sidebar and pane body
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
                                    .rounded(cx.theme().radius_lg)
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
                        .rounded(cx.theme().radius_lg)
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

/// Listener for action `A` that runs `handler` unless a modal currently blocks the workspace.
fn unblocked<A: gpui_kit::Action>(
    cx: &Context<Workspace>,
    handler: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> impl Fn(&A, &mut Window, &mut gpui_kit::App) + 'static {
    cx.listener(move |this, _: &A, window, cx| {
        if !this.is_modal_blocking() {
            handler(this, window, cx);
        }
    })
}

impl Workspace {
    fn is_disk_analyzer_active(&self) -> bool {
        self.active_tab()
            .is_some_and(|t| t.model.pane.location == Location::DiskAnalyzer)
    }
}
