//! Virtualized Details view and column headers.

use super::*;

/// Renders the virtualized tabular Details view (`28px` uniform rows + Drag & Drop).
pub fn render_details_view(
    ws: &Workspace,
    side: PaneSide,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let Some(tab) = ws.active_tab() else {
        return div().size_full().into_any_element();
    };
    let model = tab.model.pane(side);
    let pane_ui = tab.pane_ui(side);
    let row_count = model.details_rows.len();
    let sort = model.sort;
    let is_loading = model.loading;
    let error = model.error.clone();
    let (col_name_w, col_mod_w, col_type_w, col_size_w) = ws.details_column_widths();
    let pane_w = ws.measured_pane_width(side);
    let layout: DetailsColumnLayout =
        compute_details_column_layout(pane_w, col_name_w, col_mod_w, col_type_w, col_size_w);
    let active_divider = ws.column_resize.as_ref().map(|r| (r.side, r.divider));
    let x_name = 10.0 + layout.name_w;
    let x_mod = x_name
        + if layout.show_modified {
            layout.mod_w
        } else {
            0.0
        };
    let x_type = x_mod + if layout.show_type { layout.type_w } else { 0.0 };
    let x_size = x_type + if layout.show_size { layout.size_w } else { 0.0 };
    let pane_dir = model
        .location
        .as_local_path()
        .map(|path| path.to_path_buf());
    let list_id = match side {
        PaneSide::Left => "details-list-left",
        PaneSide::Right => "details-list-right",
    };
    let native_drop_active =
        ws.native_drop_hover_side == Some(side) && matches!(model.location, Location::Local(_));
    let pane_dir_drag = pane_dir.clone();
    let pane_dir_has_local = pane_dir.is_some();
    let pane_dir_int = pane_dir.clone();
    let pane_dir_ext = pane_dir.clone();
    let pane_dir_arch = pane_dir;

    v_flex()
        .size_full()
        .bg(p.canvas_bg())
        .overflow_hidden()
        .when(native_drop_active, |el| {
            el.border_1().border_color(solid(p.accent_primary))
        })
        .drag_over::<DraggedEntries>(move |style, drag, _, _| {
            if pane_dir_drag
                .as_ref()
                .is_some_and(|dest| is_valid_internal_drop_target(&drag.paths, dest))
            {
                style.border_1().border_color(solid(p.accent_primary))
            } else {
                style
            }
        })
        .drag_over::<DraggedArchiveEntries>(move |style, _, _, _| {
            if pane_dir_has_local {
                style.border_1().border_color(solid(p.accent_primary))
            } else {
                style
            }
        })
        .drag_over::<ExternalPaths>(move |style, _, _, _| {
            if pane_dir_has_local {
                style.border_1().border_color(solid(p.accent_primary))
            } else {
                style
            }
        })
        .on_drop(cx.listener(move |this, drag: &DraggedEntries, window, cx| {
            if let Some(ref dest) = pane_dir_int {
                this.handle_dropped_paths(drag.paths.clone(), dest.clone(), false, window, cx);
            }
        }))
        .on_drop(
            cx.listener(move |this, drag: &DraggedArchiveEntries, window, cx| {
                if let Some(ref dest) = pane_dir_arch {
                    this.extract_archive_entries_into(
                        drag.archive_path.clone(),
                        drag.inner_paths.clone(),
                        dest.clone(),
                        window,
                        cx,
                    );
                }
            }),
        )
        .on_drop(cx.listener(move |this, ext: &ExternalPaths, window, cx| {
            if let Some(ref dest) = pane_dir_ext {
                this.handle_dropped_paths(ext.paths().to_vec(), dest.clone(), true, window, cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                if !window.default_prevented() {
                    this.open_pane_bg_context_menu(side, ev, cx);
                }
            }),
        )
        .child(
            div()
                .w_full()
                .h(px(34.))
                .pl(px(6.))
                .flex_shrink_0()
                .bg(p.elevated_bg())
                .border_b_1()
                .border_color(p.border_cut())
                .child(
                    h_flex()
                        .relative()
                        .w_full()
                        .h_full()
                        .pl(px(10.))
                        .items_center()
                        .overflow_hidden()
                        .child(
                            h_flex()
                                .w(px(layout.name_w))
                                .h_full()
                                .flex_shrink_0()
                                .pr_2()
                                .items_center()
                                .child(sort_header_cell(
                                    side,
                                    "Name",
                                    SortColumn::Name,
                                    sort,
                                    None,
                                    false,
                                    p,
                                    cx,
                                )),
                        )
                        .when(layout.show_modified, |el| {
                            el.child(
                                h_flex()
                                    .w(px(layout.mod_w))
                                    .h_full()
                                    .flex_shrink_0()
                                    .pl_2()
                                    .pr_2()
                                    .items_center()
                                    .child(sort_header_cell(
                                        side,
                                        "Date Modified",
                                        SortColumn::Modified,
                                        sort,
                                        None,
                                        false,
                                        p,
                                        cx,
                                    )),
                            )
                        })
                        .when(layout.show_type, |el| {
                            el.child(
                                h_flex()
                                    .w(px(layout.type_w))
                                    .h_full()
                                    .flex_shrink_0()
                                    .pl_2()
                                    .pr_2()
                                    .items_center()
                                    .child(sort_header_cell(
                                        side,
                                        "Type",
                                        SortColumn::Type,
                                        sort,
                                        None,
                                        false,
                                        p,
                                        cx,
                                    )),
                            )
                        })
                        .when(layout.show_size, |el| {
                            el.child(
                                h_flex()
                                    .w(px(layout.size_w))
                                    .h_full()
                                    .flex_shrink_0()
                                    .pl_2()
                                    .pr_2()
                                    .items_center()
                                    .child(sort_header_cell(
                                        side,
                                        "Size",
                                        SortColumn::Size,
                                        sort,
                                        None,
                                        true,
                                        p,
                                        cx,
                                    )),
                            )
                        })
                        .child(div().flex_1().h_full())
                        .child(column_resize_handle(
                            side,
                            ColumnDivider::Name,
                            x_name,
                            active_divider == Some((side, ColumnDivider::Name)),
                            p,
                            cx,
                        ))
                        .when(layout.show_modified, |el| {
                            el.child(column_resize_handle(
                                side,
                                ColumnDivider::Modified,
                                x_mod,
                                active_divider == Some((side, ColumnDivider::Modified)),
                                p,
                                cx,
                            ))
                        })
                        .when(layout.show_type, |el| {
                            el.child(column_resize_handle(
                                side,
                                ColumnDivider::Type,
                                x_type,
                                active_divider == Some((side, ColumnDivider::Type)),
                                p,
                                cx,
                            ))
                        })
                        .when(layout.show_size, |el| {
                            el.child(column_resize_handle(
                                side,
                                ColumnDivider::Size,
                                x_size,
                                active_divider == Some((side, ColumnDivider::Size)),
                                p,
                                cx,
                            ))
                        }),
                ),
        )
        .child(if row_count == 0 {
            render_empty_state(is_loading, error, !model.quick_filter.trim().is_empty(), p)
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        this.begin_marquee_selection(side, ev, window, cx);
                    }),
                )
                .child(
                    uniform_list(
                        list_id,
                        row_count,
                        cx.processor(move |this, range: Range<usize>, _window, cx| {
                            render_details_rows(this, side, range, cx)
                        }),
                    )
                    .track_scroll(&pane_ui.scroll_handle)
                    .size_full(),
                )
                .when_some(ws.active_marquee_rect(side), |el, (l, t, w, h)| {
                    el.child(render_marquee_overlay(l, t, w, h, p))
                })
                .into_any_element()
        })
        .into_any_element()
}

fn render_details_rows(
    ws: &mut Workspace,
    side: PaneSide,
    range: Range<usize>,
    cx: &mut Context<Workspace>,
) -> Vec<gpui_kit::AnyElement> {
    let p = ws.palette();
    let unit = ws.settings.size_unit;
    let (col_name_w, col_mod_w, col_type_w, col_size_w) = ws.details_column_widths();
    let pane_w = ws.measured_pane_width(side);
    let layout =
        compute_details_column_layout(pane_w, col_name_w, col_mod_w, col_type_w, col_size_w);

    let Some(tab) = ws.active_tab() else {
        return Vec::new();
    };

    enum ResolvedDetailsRow {
        Header {
            label: &'static str,
            count: usize,
        },
        Entry {
            vis_idx: usize,
            entry: file_manager_core::FileEntry,
            selected: bool,
            is_cursor: bool,
        },
    }

    let mut resolved = Vec::with_capacity(range.len());
    {
        let model = tab.model.pane(side);
        for display_idx in range {
            match model.details_rows.get(display_idx).copied() {
                Some(DetailsDisplayRow::GroupHeader { label, count }) => {
                    resolved.push(ResolvedDetailsRow::Header { label, count });
                }
                Some(DetailsDisplayRow::Entry(vis_idx)) => {
                    if let Some(entry) = model.visible_entry(vis_idx) {
                        resolved.push(ResolvedDetailsRow::Entry {
                            vis_idx,
                            entry: entry.clone(),
                            selected: model.selection.contains(vis_idx),
                            is_cursor: model.selection.cursor == Some(vis_idx),
                        });
                    }
                }
                None => {}
            }
        }
    }

    let mut sys_icons = Vec::with_capacity(resolved.len());
    for item in &resolved {
        match item {
            ResolvedDetailsRow::Header { .. } => sys_icons.push(None),
            ResolvedDetailsRow::Entry { entry, .. } => {
                sys_icons.push(ws.get_or_request_entry_icon(entry, 32));
            }
        }
    }

    let details_row_h = ws.details_row_height();
    let details_icon_px = (16.0 * ws.ui_scale_factor()).round().clamp(13.0, 24.0);

    resolved
        .into_iter()
        .zip(sys_icons)
        .map(|(item, sys_icon)| match item {
            ResolvedDetailsRow::Header { label, count } => {
                let header_text: SharedString =
                    format!("{} ({})", label.to_uppercase(), count).into();
                h_flex()
                    .w_full()
                    .h(px(details_row_h))
                    .px_3()
                    .gap_2()
                    .items_center()
                    .bg(p.row_outer_bg())
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .font_semibold()
                            .text_color(solid(p.accent_primary))
                            .child(header_text),
                    )
                    .child(div().flex_1().h(px(1.)).bg(p.border_cut()))
                    .into_any_element()
            }
            ResolvedDetailsRow::Entry {
                vis_idx,
                entry,
                selected,
                is_cursor,
            } => {
                let (icon, icon_hex) = file_kind_visual(entry.kind, p);
                let is_hidden = entry.is_hidden();
                let local_path = entry
                    .location
                    .as_local_path()
                    .map(|path| path.to_path_buf());
                let is_cut = local_path.as_ref().is_some_and(|path| ws.is_path_cut(path));
                let is_dir = entry.is_dir();
                let name: SharedString = entry.name.clone().into();
                let modified: SharedString = format_timestamp(entry.modified_secs).into();
                let type_label: SharedString = entry.type_label.clone().into();
                let size_label: SharedString = match entry.size {
                    Some(bytes) => format_size(bytes, unit).into(),
                    None => "—".into(),
                };
                let is_symlink = entry.flags.contains(EntryFlags::IS_SYMLINK);
                let row_bg = if selected {
                    soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 })
                } else if vis_idx % 2 == 1 {
                    p.row_odd_bg()
                } else {
                    p.row_even_bg()
                };

                let drag_payload = build_drag_payload(ws, side, local_path.as_ref(), &entry.name);
                let archive_drag_payload = build_archive_drag_payload(ws, side, &entry);
                let drop_dir_int = if is_dir { local_path.clone() } else { None };
                let drop_dir_ext = drop_dir_int.clone();
                let drop_dir_arch = drop_dir_int.clone();

                let row = h_flex()
                    .id((
                        match side {
                            PaneSide::Left => "det-row-l",
                            PaneSide::Right => "det-row-r",
                        },
                        vis_idx,
                    ))
                    .w(px(layout.total_cols_w + 20.0))
                    .flex_shrink_0()
                    .h_full()
                    .px(px(10.))
                    .items_center()
                    .rounded(px(RADIUS_CONTROL))
                    .cursor_pointer()
                    .bg(row_bg)
                    .border_b_1()
                    .border_color(if is_cursor && selected {
                        solid(p.accent_primary)
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .hover(move |s| if selected { s } else { s.bg(p.hover_bg()) })
                    .when_some(drag_payload, |el, payload| {
                        let el = el.on_drag(payload, move |drag, cursor_offset, _, cx| {
                            cx.new(|_| DragBadgeView {
                                label: drag.label.clone(),
                                palette: p,
                                cursor_offset,
                            })
                        });
                        if cfg!(target_os = "linux") {
                            el.external_drag_payload::<DraggedEntries>(|drag, _, _| {
                                build_external_drag_payload(drag)
                            })
                        } else {
                            el
                        }
                    })
                    .when_some(archive_drag_payload, |el, payload| {
                        el.on_drag(payload, move |drag, cursor_offset, _, cx| {
                            cx.new(|_| DragBadgeView {
                                label: drag.label.clone(),
                                palette: p,
                                cursor_offset,
                            })
                        })
                    })
                    .when_some(drop_dir_int, |el, dest| {
                        let dest_hover = dest.clone();
                        el.drag_over::<DraggedEntries>(move |style, drag, _, _| {
                            if is_valid_internal_drop_target(&drag.paths, &dest_hover) {
                                style.bg(soft_tint(p.accent_primary, 0.22))
                            } else {
                                style
                            }
                        })
                        .on_drop(cx.listener(
                            move |this, drag: &DraggedEntries, window, cx| {
                                cx.stop_propagation();
                                this.handle_dropped_paths(
                                    drag.paths.clone(),
                                    dest.clone(),
                                    false,
                                    window,
                                    cx,
                                );
                            },
                        ))
                    })
                    .when_some(drop_dir_arch, |el, dest| {
                        el.drag_over::<DraggedArchiveEntries>(move |style, _, _, _| {
                            style.bg(soft_tint(p.accent_primary, 0.22))
                        })
                        .on_drop(cx.listener(
                            move |this, drag: &DraggedArchiveEntries, window, cx| {
                                cx.stop_propagation();
                                this.extract_archive_entries_into(
                                    drag.archive_path.clone(),
                                    drag.inner_paths.clone(),
                                    dest.clone(),
                                    window,
                                    cx,
                                );
                            },
                        ))
                    })
                    .when_some(drop_dir_ext, |el, dest| {
                        el.drag_over::<ExternalPaths>(move |style, _, _, _| {
                            style.bg(soft_tint(p.accent_primary, 0.22))
                        })
                        .on_drop(cx.listener(
                            move |this, ext: &ExternalPaths, window, cx| {
                                cx.stop_propagation();
                                this.handle_dropped_paths(
                                    ext.paths().to_vec(),
                                    dest.clone(),
                                    true,
                                    window,
                                    cx,
                                );
                            },
                        ))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.handle_entry_left_click(side, vis_idx, ev, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            this.handle_entry_right_click(side, vis_idx, ev, cx);
                        }),
                    )
                    .child(
                        h_flex()
                            .w(px(layout.name_w))
                            .flex_shrink_0()
                            .min_w_0()
                            .overflow_hidden()
                            .pr_2()
                            .gap_2()
                            .items_center()
                            .child(render_row_entry_icon(
                                sys_icon,
                                icon,
                                icon_hex,
                                details_icon_px,
                                true,
                                is_hidden,
                                is_cut,
                                p,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(if is_cut {
                                        solid(p.text_muted)
                                    } else if is_hidden {
                                        solid(p.text_secondary)
                                    } else {
                                        solid(p.text_primary)
                                    })
                                    .child(name),
                            )
                            .when(is_symlink, |el| {
                                el.child(
                                    Icon::new(LucideIcon::Link)
                                        .xsmall()
                                        .text_color(solid(p.text_muted)),
                                )
                            }),
                    )
                    .when(layout.show_modified, |el| {
                        el.child(
                            div()
                                .w(px(layout.mod_w))
                                .flex_shrink_0()
                                .overflow_hidden()
                                .pl_2()
                                .pr_2()
                                .truncate()
                                .text_xs()
                                .text_color(solid(p.text_secondary))
                                .child(modified),
                        )
                    })
                    .when(layout.show_type, |el| {
                        el.child(
                            div()
                                .w(px(layout.type_w))
                                .flex_shrink_0()
                                .overflow_hidden()
                                .pl_2()
                                .pr_2()
                                .truncate()
                                .text_xs()
                                .text_color(solid(p.text_muted))
                                .child(type_label),
                        )
                    })
                    .when(layout.show_size, |el| {
                        el.child(
                            div()
                                .w(px(layout.size_w))
                                .flex_shrink_0()
                                .overflow_hidden()
                                .pl_2()
                                .pr_2()
                                .text_right()
                                .truncate()
                                .text_xs()
                                .text_color(solid(p.text_secondary))
                                .child(size_label),
                        )
                    });

                h_flex()
                    .w_full()
                    .h(px(details_row_h))
                    .pl(px(6.))
                    .bg(p.row_outer_bg())
                    .child(row)
                    .into_any_element()
            }
        })
        .collect()
}

/// Wraps a fixed-width Details header cell with a draggable left-edge column resize handle
/// (double-click any divider to reset default widths).
fn column_resize_handle(
    side: PaneSide,
    divider: ColumnDivider,
    boundary_x: f32,
    active: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let div_id = match (side, divider) {
        (PaneSide::Left, ColumnDivider::Name) => "col-div-l-name",
        (PaneSide::Left, ColumnDivider::Modified) => "col-div-l-mod",
        (PaneSide::Left, ColumnDivider::Type) => "col-div-l-type",
        (PaneSide::Left, ColumnDivider::Size) => "col-div-l-size",
        (PaneSide::Right, ColumnDivider::Name) => "col-div-r-name",
        (PaneSide::Right, ColumnDivider::Modified) => "col-div-r-mod",
        (PaneSide::Right, ColumnDivider::Type) => "col-div-r-type",
        (PaneSide::Right, ColumnDivider::Size) => "col-div-r-size",
    };

    div()
        .id(div_id)
        .absolute()
        .left(px(boundary_x - 4.5))
        .top_0()
        .bottom_0()
        .w(px(9.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_col_resize()
        .hover(move |s| s.bg(soft_tint(p.accent_primary, 0.2)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                this.begin_column_resize(side, divider, ev, cx);
            }),
        )
        .child(
            div()
                .w(if active { px(2.) } else { px(1.) })
                .h(px(16.))
                .rounded(px(1.))
                .bg(if active {
                    solid(p.accent_primary)
                } else {
                    solid(p.border_subtle)
                }),
        )
}

#[allow(clippy::too_many_arguments)]
fn sort_header_cell(
    side: PaneSide,
    label: &'static str,
    column: SortColumn,
    sort: SortSpec,
    width_px: Option<f32>,
    align_right: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let is_active = sort.column == column;
    let descending = sort.descending;
    let id = match (side, column) {
        (PaneSide::Left, SortColumn::Name) => "hdr-l-name",
        (PaneSide::Left, SortColumn::Modified) => "hdr-l-mod",
        (PaneSide::Left, SortColumn::Type) => "hdr-l-type",
        (PaneSide::Left, SortColumn::Size) => "hdr-l-size",
        (PaneSide::Right, SortColumn::Name) => "hdr-r-name",
        (PaneSide::Right, SortColumn::Modified) => "hdr-r-mod",
        (PaneSide::Right, SortColumn::Type) => "hdr-r-type",
        (PaneSide::Right, SortColumn::Size) => "hdr-r-size",
    };

    h_flex()
        .id(id)
        .h_full()
        .gap_1()
        .items_center()
        .overflow_hidden()
        .cursor_pointer()
        .when(align_right, |el| el.justify_end())
        .map(|el| match width_px {
            Some(w) => el.w(px(w)).flex_shrink_0(),
            None => el.flex_1().min_w_0(),
        })
        .text_xs()
        .font_medium()
        .text_color(if is_active {
            solid(p.text_primary)
        } else {
            solid(p.text_secondary)
        })
        .hover(move |s| s.text_color(solid(p.text_primary)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_sort_column(side, column, cx);
        }))
        .child(div().min_w_0().truncate().child(label))
        .when(is_active, |el| {
            el.child(
                Icon::new(if descending {
                    LucideIcon::ChevronDown
                } else {
                    LucideIcon::ChevronUp
                })
                .xsmall(),
            )
        })
}
