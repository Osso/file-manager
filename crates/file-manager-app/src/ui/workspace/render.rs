//! GPUI workspace layout and rendering.

use super::*;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{Div, Stateful};

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for stale in self.stale_gpu_images.drain(..) {
            release_gpu_image(window, stale);
        }
        self.settle_focus(window, cx);
        self.capture_window_geometry(window, Some(cx));
        self.sync_window_title(window);
        self.sync_columns(cx);
        let p = self.palette();
        let body = render_body(self, cx);
        v_flex()
            .id("file-manager-workspace")
            .key_context(self.key_context())
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .bg(p.window_bg())
            .text_color(solid(p.text_primary))
            .when_some(self.custom_font(), |el, font| el.font_family(font))
            .overflow_hidden()
            .map(|el| bind_pointer_handlers(el, cx))
            .map(|el| bind_workspace_actions(el, cx))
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
            .map(|el| add_overlays(el, self, window, cx))
    }
}

impl Workspace {
    /// `FileManagerWorkspace`, plus `QuickLook` while Quick Look is open with no modal over it.
    fn key_context(&self) -> gpui_kit::KeyContext {
        let mut key_context = gpui_kit::KeyContext::default();
        key_context.add("FileManagerWorkspace");
        if self.quicklook_open && !self.is_modal_blocking() {
            key_context.add("QuickLook");
        }
        key_context
    }

    /// The font family set in the settings, when not blank.
    fn custom_font(&self) -> Option<SharedString> {
        let font = self.settings.font_family.as_deref().map(str::trim)?;
        (!font.is_empty()).then(|| SharedString::from(font.to_string()))
    }
}

/// Keys, drags, mouse moves and releases, and the mouse Back / Forward buttons.
fn bind_pointer_handlers(el: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    el.on_key_down(cx.listener(Workspace::handle_key_down))
        .on_drag_move::<DraggedEntries>(cx.listener(Workspace::handle_entries_drag_move))
        .on_drag_move::<DraggedArchiveEntries>(cx.listener(|this, _, _, _| {
            this.pending_collapse_selection = None;
        }))
        .on_mouse_move(cx.listener(Workspace::handle_mouse_move))
        .on_mouse_up(MouseButton::Left, cx.listener(Workspace::handle_mouse_up))
        .on_mouse_up_out(MouseButton::Left, cx.listener(Workspace::handle_mouse_up))
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Back),
            cx.listener(|this, _: &MouseDownEvent, window, cx| {
                this.mouse_navigate(NavigationDirection::Back, window, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Forward),
            cx.listener(|this, _: &MouseDownEvent, window, cx| {
                this.mouse_navigate(NavigationDirection::Forward, window, cx);
            }),
        )
}

/// Everything drawn over the pane, bottom to top: the picker bar, the transfer drawer, the
/// context menu, Quick Look, the search, rename and palette overlays, modals, a name clash,
/// and the toast.
fn add_overlays(
    el: Stateful<Div>,
    ws: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let p = ws.palette();
    let has_transfers = !ws.transfers.is_empty();
    // Optional XDG File Picker action bar (--file-picker / --save-picker / --directory)
    el.when_some(ws.file_picker.as_ref(), |el, picker| {
        el.child(render_file_picker_bar(picker, p, cx))
    })
    // Bottom-right floating transfer queue drawer
    .when(has_transfers, |el| el.child(render_transfer_drawer(ws, cx)))
    // Floating context menu overlay
    .when_some(ws.context_menu.clone(), |el, menu| {
        el.child(render_context_menu(ws, &menu, window, cx))
    })
    // QuickLook Spacebar modal overlay
    .when_some(ws.quicklook_entry(), |el, entry| {
        el.child(render_quicklook_modal(ws, &entry, &ws.preview_payload, cx))
    })
    .map(|el| add_modal_overlays(el, ws, cx))
    // Bottom-right toast, above every overlay so errors raised inside a modal are seen
    // (lifted above the transfer drawer when it is visible)
    .when_some(ws.toast.clone(), |el, toast| {
        el.child(render_toast(toast, has_transfers, p, cx))
    })
}

/// Global search, bulk rename, the palette, the active modal and a name clash, in that order.
fn add_modal_overlays(
    el: Stateful<Div>,
    ws: &Workspace,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    // Global Search overlay (Ctrl+K)
    el.when_some(ws.global_search.as_ref(), |el, gs| {
        el.child(render_global_search_modal(ws, gs, cx))
    })
    // Bulk Rename overlay (Ctrl+Shift+R)
    .when_some(ws.bulk_rename.as_ref(), |el, br| {
        el.child(render_bulk_rename_modal(ws, br, cx))
    })
    // Command Palette overlay (Ctrl+Shift+P)
    .when_some(ws.command_palette.as_ref(), |el, cp| {
        el.child(render_command_palette_modal(ws, cp, cx))
    })
    // Active modal overlay (Settings / Prompts / Confirmations)
    .when_some(ws.active_modal.clone(), |el, modal| {
        el.child(render_active_modal(ws, &modal, cx))
    })
    // Highest-priority Conflict Resolution modal
    .when_some(ws.conflict_queue.front(), |el, prompt| {
        el.child(render_conflict_modal(ws, prompt, cx))
    })
}

impl Workspace {
    /// Mouse Back / Forward side buttons walk the active tab's history unless a modal is open.
    fn mouse_navigate(
        &mut self,
        direction: NavigationDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.default_prevented() || self.is_modal_blocking() || self.active_tab().is_none() {
            return;
        }
        match direction {
            NavigationDirection::Back => self.go_back(window, cx),
            NavigationDirection::Forward => self.go_forward(window, cx),
        }
    }
}

/// The pane, with the resizable sidebar to its left when it is shown.
fn render_body(ws: &mut Workspace, cx: &mut Context<Workspace>) -> gpui_kit::AnyElement {
    let main_pane = render_pane(ws, cx).into_any_element();
    if !ws.settings.show_sidebar {
        return main_pane;
    }
    h_resizable("sidebar-main-split")
        .with_handle_appearance(crisp_resize_handle_appearance(ws.palette()))
        .child(
            resizable_panel()
                .size(px(256.))
                .size_range(px(200.)..px(380.))
                .fixed()
                .child(render_sidebar(ws, cx)),
        )
        .child(resizable_panel().child(main_pane))
        .into_any_element()
}

/// Workspace-wide keyboard actions (tabs, navigation, clipboard, file operations, overlays).
fn bind_workspace_actions(el: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let el = bind_tab_and_navigation_actions(el, cx);
    let el = bind_overlay_actions(el, cx);
    bind_item_actions(el, cx)
}

/// Tabs, back/forward/up, the address bar and refresh.
fn bind_tab_and_navigation_actions(
    el: Stateful<Div>,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    el.on_action(unblocked::<NewTab>(cx, |this, window, cx| {
        this.open_new_tab(Location::home(), window, cx);
    }))
    .on_action(cx.listener(|this, _: &NextPickerFilter, _, cx| {
        // Not a filter switch (no picker, fewer than 2 filters): Ctrl+T keeps opening a tab.
        if !this.cycle_picker_filter(1, cx) {
            cx.propagate();
        }
    }))
    .on_action(cx.listener(|this, _: &PrevPickerFilter, _, cx| {
        if !this.cycle_picker_filter(-1, cx) {
            cx.propagate();
        }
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
    .on_action(cx.listener(|this, tab: &SelectTabNumber, window, cx| {
        if !this.is_modal_blocking() {
            this.select_tab(tab.0 - 1, window, cx);
        }
    }))
    .on_action(unblocked::<FocusAddressBar>(
        cx,
        Workspace::begin_edit_address,
    ))
    .on_action(unblocked::<GoBack>(cx, Workspace::go_back))
    .on_action(unblocked::<GoForward>(cx, Workspace::go_forward))
    .on_action(unblocked::<GoUp>(cx, Workspace::go_up))
    .on_action(unblocked::<RefreshPane>(cx, |this, _, cx| {
        this.refresh_pane(cx)
    }))
}

/// Favorites, global search, the palette, bulk rename, settings, Escape and Quit.
fn bind_overlay_actions(el: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    el.on_action(cx.listener(|this, _: &OpenFavorites, window, cx| {
        this.open_favorites(window, cx);
    }))
    .on_action(cx.listener(|this, _: &FocusTransfers, _, cx| {
        this.toggle_transfer_cursor(cx);
    }))
    .map(|el| bind_overlay_toggles(el, cx))
    .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
        // Like overlay_toggle: replacing an open dialog would lose what was typed in it.
        if !this.blocks_overlay_toggle() {
            this.open_settings_modal(cx);
        }
    }))
    .on_action(cx.listener(|this, _: &CancelOrDismiss, window, cx| {
        this.cancel_or_dismiss(window, cx);
    }))
    .on_action(cx.listener(|this, _: &Quit, window, cx| {
        this.request_app_quit(Some(window), cx);
    }))
}

/// The shortcuts that open or close global search, the palette and bulk rename.
fn bind_overlay_toggles(el: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    el.on_action(overlay_toggle::<OpenGlobalSearch>(
        cx,
        |this| this.global_search.is_some(),
        Workspace::open_global_search,
        Workspace::close_global_search,
    ))
    .on_action(overlay_toggle::<OpenCommandPalette>(
        cx,
        |this| this.command_palette.is_some(),
        Workspace::open_command_palette,
        Workspace::close_command_palette,
    ))
    .on_action(overlay_toggle::<OpenBulkRename>(
        cx,
        |this| this.bulk_rename.is_some(),
        Workspace::open_bulk_rename_for_pane,
        Workspace::close_bulk_rename,
    ))
}

/// Actions on the listed items and the view: sidebar and hidden files, select all, the
/// clipboard, undo, new folder, rename, Open With and delete.
fn bind_item_actions(el: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let el = bind_view_and_clipboard_actions(el, cx);
    bind_item_edit_actions(el, cx)
}

/// The sidebar and hidden-files toggles, select all, the clipboard, undo and redo.
fn bind_view_and_clipboard_actions(
    el: Stateful<Div>,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    el.on_action(unblocked::<ToggleSidebar>(cx, |this, _, cx| {
        this.toggle_sidebar(cx)
    }))
    .on_action(unblocked::<ToggleHiddenFiles>(cx, |this, _, cx| {
        this.toggle_hidden_for_pane(cx)
    }))
    .on_action(on_listed_items::<SelectAllItems>(cx, |this, _, cx| {
        this.select_all_listed(cx)
    }))
    .on_action(on_listed_items::<CopySelected>(cx, |this, _, cx| {
        this.copy_or_cut_selected(false, cx)
    }))
    .on_action(on_listed_items::<CutSelected>(cx, |this, _, cx| {
        this.copy_or_cut_selected(true, cx)
    }))
    .on_action(on_items::<PasteItems>(cx, |this, _, cx| {
        this.paste_into_active_folder(cx)
    }))
    .on_action(on_items::<UndoActionCmd>(cx, |this, _, cx| {
        this.undo_last_action(cx)
    }))
    .on_action(on_items::<RedoActionCmd>(cx, |this, _, cx| {
        this.redo_last_action(cx)
    }))
}

/// New folder, rename, Open With and delete.
fn bind_item_edit_actions(el: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    el.on_action(unblocked::<CreateNewFolder>(cx, |this, window, cx| {
        this.prompt_new_folder_in_active_folder(window, cx)
    }))
    // While a Columns folder loads, the selection still points into the folder before.
    .on_action(unblocked::<RenameSelected>(cx, |this, window, cx| {
        if !this.columns_loading() {
            this.prompt_rename_selected(window, cx);
        }
    }))
    .on_action(unblocked::<OpenWithSelected>(cx, |this, _, _| {
        if this.columns_loading() {
            return;
        }
        if let Some(path) = this.open_with_target() {
            this.open_with_for(&path);
        }
    }))
    .on_action(on_listed_items::<DeleteToTrash>(cx, |this, _, cx| {
        this.delete_selected(false, cx)
    }))
    .on_action(on_listed_items::<DeletePermanent>(cx, |this, _, cx| {
        this.delete_selected(true, cx)
    }))
}

impl Workspace {
    /// Puts the focus back where the keys must go before a frame is drawn.
    fn settle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A button or field that had the focus went away (a dialog closed by its Cancel button
        // or a click outside): the list takes it back, so the keys keep working.
        // The same when a modal that held the focus closed.
        if window.focused(cx).is_none()
            || (self.active_modal.is_none() && self.modal_focus.is_focused(window))
        {
            self.focus_handle.focus(window, cx);
        }
        // A modal without a text field takes the focus when it opens (or when the list took it
        // back, as for a transfer conflict), so Tab stays inside it.
        if self.modal_takes_focus() && !self.modal_focus.contains_focused(window, cx) {
            self.modal_focus.focus(window, cx);
        }
    }

    /// The entry Quick Look shows while it is open: the primary selected one.
    fn quicklook_entry(&self) -> Option<file_manager_core::FileEntry> {
        if !self.quicklook_open {
            return None;
        }
        self.active_tab()
            .and_then(|t| t.model.pane.primary_selected_entry())
            .cloned()
    }

    /// A dialog or a pending name clash keeps global search, the palette, bulk rename and
    /// settings from opening or closing.
    fn blocks_overlay_toggle(&self) -> bool {
        self.active_modal.is_some() || !self.conflict_queue.is_empty()
    }

    /// Ctrl+A: selects every listed item.
    fn select_all_listed(&mut self, cx: &mut Context<Self>) {
        if self.is_trash_active() {
            self.trash_selection.select_all(self.trash_items.len());
            cx.notify();
        } else if let Some(tab) = self.active_tab_mut() {
            let pane = &mut tab.model.pane;
            let total = pane.filtered_indices.len();
            pane.selection.select_all(total);
            pane.recompute_selection_bytes();
            cx.notify();
        }
    }

    /// Ctrl+V: pastes the clipboard into the active folder when it is a local one.
    fn paste_into_active_folder(&mut self, cx: &mut Context<Self>) {
        let dir = self.active_tab().and_then(|t| {
            t.model
                .pane
                .location
                .as_local_path()
                .map(|p| p.to_path_buf())
        });
        if let Some(dest) = dir {
            self.paste_clipboard_into(dest, cx);
        }
    }

    /// Asks for the name of a new folder in the active folder when it is a local one.
    fn prompt_new_folder_in_active_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let loc_info = self.active_tab().map(|t| t.model.pane.location.clone());
        if let Some(Location::Local(dir)) = loc_info {
            self.open_new_folder_prompt(dir, window, cx);
        }
    }

    /// F2: asks for a new name for the primary selected entry when it is a local one.
    fn prompt_rename_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let info = self.active_tab().and_then(|t| {
            let entry = t.model.pane.primary_selected_entry()?;
            Some((entry.location.clone(), entry.name.clone()))
        });
        if let Some((Location::Local(path), name)) = info {
            self.open_rename_prompt(path, name, window, cx);
        }
    }

    /// Delete / Shift+Delete (`permanent`): in the Trash, deletes the selected items
    /// permanently; in the disk analyzer, asks about the selected node; elsewhere trashes the selection or asks
    /// before deleting it permanently.
    fn delete_selected(&mut self, permanent: bool, cx: &mut Context<Self>) {
        if self.is_trash_active() {
            self.purge_trash_entries(self.selected_trash_entries());
        } else if self.is_disk_analyzer_active() {
            if let Some(nid) = self.disk_analyzer.selected_node {
                if permanent {
                    self.prompt_permanent_delete_disk_node(nid, cx);
                } else {
                    self.prompt_trash_disk_node(nid, cx);
                }
            }
        } else if permanent {
            self.prompt_permanent_delete(cx);
        } else {
            self.trash_selected(cx);
        }
    }
}

type WorkspaceStep = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);

/// Listener for an overlay's shortcut: opens the overlay, or closes it when `is_open`. Does
/// nothing while [`Workspace::blocks_overlay_toggle`]: replacing an open dialog would lose
/// what was typed in it.
fn overlay_toggle<A: gpui_kit::Action>(
    cx: &Context<Workspace>,
    is_open: fn(&Workspace) -> bool,
    open: WorkspaceStep,
    close: WorkspaceStep,
) -> impl Fn(&A, &mut Window, &mut gpui_kit::App) + 'static {
    cx.listener(move |this, _: &A, window, cx| {
        if this.blocks_overlay_toggle() {
            return;
        }
        if is_open(this) {
            close(this, window, cx);
        } else {
            open(this, window, cx);
        }
    })
}

/// Listener for action `A` that runs `handler` unless a modal currently blocks the workspace.
fn unblocked<A: gpui_kit::Action>(
    cx: &Context<Workspace>,
    handler: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> impl Fn(&A, &mut Window, &mut gpui_kit::App) + 'static {
    cx.listener(move |this, _: &A, window, cx| {
        if this.is_modal_blocking() {
            // The key goes on to the key-down handler, which gives it to the open modal
            // (Delete and Alt+Up in Favorites).
            cx.propagate();
        } else {
            handler(this, window, cx);
        }
    })
}

/// Listener for an action on the listed items (select all, copy, paste, undo, delete):
/// like [`unblocked`], and only while the list has the focus. In a text field the field handles
/// these keys; one it passes on (Ctrl+C with no text selected, Ctrl+Z with nothing to undo)
/// must not copy files or undo a file operation.
fn on_items<A: gpui_kit::Action>(
    cx: &Context<Workspace>,
    handler: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> impl Fn(&A, &mut Window, &mut gpui_kit::App) + 'static {
    unblocked::<A>(cx, move |this, window, cx| {
        if this.focus_handle.is_focused(window) {
            handler(this, window, cx);
        }
    })
}

/// Like [`on_items`], for an action on the selected entries (select all, copy, cut, delete):
/// it does nothing while a Columns folder loads, as the arrow keys do.
fn on_listed_items<A: gpui_kit::Action>(
    cx: &Context<Workspace>,
    handler: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> impl Fn(&A, &mut Window, &mut gpui_kit::App) + 'static {
    on_items::<A>(cx, move |this, window, cx| {
        if !this.columns_loading() {
            handler(this, window, cx);
        }
    })
}

impl Workspace {
    pub(super) fn is_trash_active(&self) -> bool {
        self.active_tab()
            .is_some_and(|t| t.model.pane.location == Location::Trash)
    }

    pub(super) fn is_disk_analyzer_active(&self) -> bool {
        self.active_tab()
            .is_some_and(|t| t.model.pane.location == Location::DiskAnalyzer)
    }
}

impl Workspace {
    /// Escape: close the topmost overlay, else leave address editing, else clear the filter,
    /// else cancel the file picker.
    fn cancel_or_dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.dismiss_top_layer(window, cx) {
            self.cancel_pane_state(window, cx);
        }
    }

    /// Closes the topmost menu, prompt, dialog, QuickLook or error toast; `false` when none is
    /// open.
    fn dismiss_top_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.context_menu.is_some() {
            self.dismiss_context_menu(cx);
        } else if !self.conflict_queue.is_empty() {
            self.resolve_active_conflict(ConflictResolution::Cancel, cx);
        } else if self.transfer_cursor().is_some() {
            self.leave_transfer_cursor(cx);
        } else if self.disk_analyzer.confirm_trash.is_some() {
            self.cancel_trash_disk_node(cx);
        } else if self.command_palette.is_some() {
            self.close_command_palette(window, cx);
        } else if self.bulk_rename.is_some() {
            self.close_bulk_rename(window, cx);
        } else if self.global_search.is_some() {
            self.close_global_search(window, cx);
        } else if matches!(self.active_modal, Some(ActiveModal::ConfirmReplace { .. })) {
            self.close_replace_prompt(window, cx);
        } else if self.active_modal.is_some() {
            // Before QuickLook: a prompt opened over it (F2, password) is the top layer.
            self.close_modal(cx);
            self.focus_handle.focus(window, cx);
        } else if self.quicklook_open {
            self.close_quicklook(cx);
            self.focus_handle.focus(window, cx);
        } else if self.shows_error_toast() {
            self.toast = None;
            cx.notify();
        } else {
            return false;
        }
        true
    }

    fn shows_error_toast(&self) -> bool {
        self.toast
            .as_ref()
            .is_some_and(|toast| toast.kind == ToastKind::Error)
    }

    /// With nothing over the pane: stops a disk scan, clears a filter, ends an address edit,
    /// or cancels the file picker, the first that applies.
    fn cancel_pane_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.disk_analyzer.scanning && self.is_disk_analyzer_active() {
            self.cancel_disk_scan(cx);
        } else if self.is_disk_analyzer_active()
            && (!self.disk_analyzer.filter_query.is_empty()
                || self
                    .disk_analyzer
                    .filter_input
                    .focus_handle(cx)
                    .is_focused(window))
        {
            // An empty filter too gives the keys back to the list.
            self.clear_disk_filter(window, cx);
            self.focus_handle.focus(window, cx);
        } else if let Some(tab) = self.active_tab() {
            let tab_id = tab.model.id;
            if tab.ui.editing_address {
                self.cancel_address_edit(tab_id, window, cx);
                self.focus_handle.focus(window, cx);
            } else if !tab.model.pane.quick_filter.is_empty()
                || (tab.ui.filter_open && self.file_picker.is_none())
            {
                // An open, empty filter box closes too (the picker's always shows).
                self.clear_pane_filter(window, cx);
                self.focus_handle.focus(window, cx);
            } else if self.file_picker.is_some() {
                self.cancel_file_picker();
            }
        }
    }
}

/// Bottom bar of picker mode: title, optional save-name field, Cancel and confirm buttons.
fn render_file_picker_bar(
    picker: &FilePickerState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let (title_hint, confirm_label) = picker_labels(&picker.options);
    let filter_label = picker_filter_label(picker);
    let can_cycle = picker.filters.len() >= 2 && !picker.options.directory;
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
        .when_some(filter_label.as_deref(), |bar, label| {
            bar.child(
                div()
                    .truncate()
                    .text_xs()
                    .text_color(solid(p.text_muted))
                    .child(label.to_string()),
            )
        })
        .when(can_cycle, |bar| {
            bar.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(solid(p.text_muted))
                    .child("Ctrl+T: next filter"),
            )
        })
        .when_some(picker.save_input.as_ref(), |bar, inp| {
            bar.child(render_save_name_field(inp, p, cx))
        })
        .child(render_picker_buttons(confirm_label, cx))
}

/// The active filter's name for the picker bar, when there is one.
fn picker_filter_label(picker: &FilePickerState) -> Option<String> {
    picker
        .active_filter
        .and_then(|index| picker.filters.get(index))
        .map(|filter| filter.name.clone())
}

/// The bar's title (the portal's, else one for the picker kind) and the confirm button label.
fn picker_labels(options: &FilePickerOptions) -> (SharedString, &'static str) {
    let (default_title, confirm_label) = if options.save {
        ("Save File", "Save")
    } else if options.directory {
        ("Choose Folder", "Select Folder")
    } else if options.multiple {
        ("Choose Files", "Open")
    } else {
        ("Choose File", "Open")
    };
    let title = options
        .title
        .clone()
        .unwrap_or_else(|| default_title.to_string());
    (title.into(), confirm_label)
}

fn render_save_name_field(
    inp: &Entity<InputState>,
    p: Palette,
    cx: &Context<Workspace>,
) -> impl IntoElement {
    div()
        .flex_1()
        .max_w(px(420.))
        .h(px(30.))
        .px_2()
        .rounded(cx.theme().radius_lg)
        .bg(solid(p.bg_base))
        .border_1()
        .border_color(solid(p.border))
        .child(Input::new(inp).with_size(Size::Small).appearance(false))
}

fn render_picker_buttons(
    confirm_label: &'static str,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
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
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_file_picker(cx);
                })),
        )
}

/// Bottom-right toast banner, lifted when the transfer drawer is hidden; click dismisses it.
fn render_toast(
    toast: ToastBanner,
    has_transfers: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let dot_hex = match toast.kind {
        ToastKind::Info => p.status_info,
        ToastKind::Success => p.status_success,
        ToastKind::Error => p.status_error,
    };
    h_flex()
        .id("toast-banner")
        .absolute()
        .right(px(16.))
        .bottom(if has_transfers { px(16.) } else { px(34.) })
        // A long message (an error naming paths) wraps instead of running off the window.
        .max_w(px(560.))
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
        .child(toast_dot(dot_hex))
        .child(
            div()
                .min_w_0()
                .text_xs()
                .text_color(solid(p.text_primary))
                .child(toast.message),
        )
}

/// The small round mark in the toast's kind colour.
fn toast_dot(hex: u32) -> impl IntoElement {
    div().w(px(6.)).h(px(6.)).rounded(px(999.)).bg(solid(hex))
}
