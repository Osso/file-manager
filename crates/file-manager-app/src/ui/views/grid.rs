//! Virtualized thumbnail grid and tiles.

use super::*;

/// Renders a virtualized Grid of flat tiles powered by native Windows Shell thumbnails.
pub fn render_grid_view(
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
    let total = model.filtered_indices.len();
    let is_loading = model.loading;
    let error = model.error.clone();
    let pane_dir = model
        .location
        .as_local_path()
        .map(|path| path.to_path_buf());
    let cols = ws.grid_view_columns(tab.model.split_enabled);
    let group_by = model.group_by;
    let grouped_rows = if group_by != GroupBy::None {
        Some(model.build_grid_display_rows(cols))
    } else {
        None
    };
    let row_count = total.div_ceil(cols);
    let list_id = match side {
        PaneSide::Left => "grid-list-left",
        PaneSide::Right => "grid-list-right",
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
        .child(if total == 0 {
            render_empty_state(is_loading, error, !model.quick_filter.trim().is_empty(), p)
                .into_any_element()
        } else if let Some(grouped) = grouped_rows {
            let tile_size = f32::from(ws.settings.grid_item_size.clamp(80, 180));
            let row_h = ws.grid_row_height();
            let icon_box = (tile_size * 0.46).round().clamp(34.0, 86.0);
            let icon_glyph = (tile_size * 0.26).round().clamp(18.0, 46.0);
            let unit = ws.settings.size_unit;

            v_flex()
                .id((list_id, 99usize))
                .size_full()
                .overflow_y_scroll()
                .py_1()
                .children(grouped.into_iter().take(240).enumerate().map(
                    |(g_idx, grow)| match grow {
                        GridDisplayRow::GroupHeader { label, count } => {
                            let header_text: SharedString =
                                format!("{} ({})", label.to_uppercase(), count).into();
                            h_flex()
                                .id((list_id, 10_000 + g_idx))
                                .w_full()
                                .h(px(28.))
                                .px_3()
                                .gap_2()
                                .items_center()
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
                        GridDisplayRow::Entries(vis_indices) => {
                            let pad_count = cols.saturating_sub(vis_indices.len());
                            h_flex()
                                .w_full()
                                .h(px(row_h))
                                .px_3()
                                .py_1p5()
                                .gap_2()
                                .items_center()
                                .children(vis_indices.into_iter().filter_map(|vis_idx| {
                                    let entry = model.visible_entry(vis_idx)?.clone();
                                    let selected_val = model.selection.contains(vis_idx);
                                    let (icon, icon_hex) = file_kind_visual(entry.kind, p);
                                    let local_path =
                                        entry.location.as_local_path().map(PathBuf::from);
                                    let is_cut = local_path
                                        .as_ref()
                                        .is_some_and(|path| ws.is_path_cut(path));
                                    let is_dir = entry.is_dir();
                                    let name: SharedString = entry.name.clone().into();
                                    let sub: SharedString = if is_dir {
                                        "Folder".into()
                                    } else if let Some(bytes) = entry.size {
                                        format_size(bytes, unit).into()
                                    } else {
                                        entry.type_label.clone().into()
                                    };
                                    let visual = div()
                                        .w(px(icon_box))
                                        .h(px(icon_box))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(RADIUS_CONTROL))
                                        .bg(soft_tint(icon_hex, 0.14))
                                        .child(Icon::new(icon).size(px(icon_glyph)).text_color(
                                            if is_cut {
                                                solid(p.text_muted)
                                            } else {
                                                solid(icon_hex)
                                            },
                                        ));
                                    Some(
                                        v_flex()
                                            .id((
                                                match side {
                                                    PaneSide::Left => "grid-grp-l",
                                                    PaneSide::Right => "grid-grp-r",
                                                },
                                                vis_idx,
                                            ))
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .p_2()
                                            .gap_1p5()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(RADIUS_ROW))
                                            .cursor_pointer()
                                            .bg(if selected_val {
                                                soft_tint(
                                                    p.accent_primary,
                                                    if p.is_dark { 0.16 } else { 0.12 },
                                                )
                                            } else {
                                                p.card_bg()
                                            })
                                            .border_1()
                                            .border_color(if selected_val {
                                                solid(p.accent_primary)
                                            } else {
                                                p.border_cut()
                                            })
                                            .hover(move |s| {
                                                if selected_val {
                                                    s
                                                } else {
                                                    s.bg(p.card_hover_bg())
                                                        .border_color(solid(p.border))
                                                }
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(
                                                    move |this, ev: &MouseDownEvent, window, cx| {
                                                        this.handle_entry_left_click(
                                                            side, vis_idx, ev, window, cx,
                                                        );
                                                    },
                                                ),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                cx.listener(
                                                    move |this, ev: &MouseDownEvent, window, cx| {
                                                        window.prevent_default();
                                                        this.handle_entry_right_click(
                                                            side, vis_idx, ev, cx,
                                                        );
                                                    },
                                                ),
                                            )
                                            .child(visual)
                                            .child(
                                                div()
                                                    .w_full()
                                                    .text_center()
                                                    .truncate()
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(solid(p.text_primary))
                                                    .child(name),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .text_color(solid(p.text_muted))
                                                    .child(sub),
                                            ),
                                    )
                                }))
                                .children((0..pad_count).map(|_| div().flex_1().min_w_0()))
                                .into_any_element()
                        }
                    },
                ))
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
                            render_grid_rows(this, side, cols, range, cx)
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

fn render_grid_rows(
    ws: &mut Workspace,
    side: PaneSide,
    cols: usize,
    range: Range<usize>,
    cx: &mut Context<Workspace>,
) -> Vec<gpui_kit::AnyElement> {
    let p = ws.palette();
    let unit = ws.settings.size_unit;

    // Collect visible entries for this range first so we can query/enqueue thumbnails cleanly.
    let total = ws
        .active_tab()
        .map(|t| t.model.pane(side).filtered_indices.len())
        .unwrap_or(0);
    if total == 0 {
        return Vec::new();
    }

    let first_idx = range.start * cols;
    let last_idx = (range.end * cols).min(total);
    let mut visible_items = Vec::with_capacity(last_idx.saturating_sub(first_idx));
    if let Some(tab) = ws.active_tab() {
        let model = tab.model.pane(side);
        for vis_idx in first_idx..last_idx {
            if let Some(entry) = model.visible_entry(vis_idx) {
                visible_items.push((vis_idx, entry.clone(), model.selection.contains(vis_idx)));
            }
        }
    }

    // Resolve or enqueue native OS thumbnails/icons strictly for the visible viewport range.
    let icon_style = ws.settings.icon_style;
    let tile_size = f32::from(ws.settings.grid_item_size.clamp(80, 180));
    let row_h = ws.grid_row_height();
    let thumb_box_w = (tile_size * 0.72).round().clamp(48.0, 148.0);
    let thumb_box_h = (tile_size * 0.56).round().clamp(38.0, 114.0);
    let folder_box = (tile_size * 0.46).round().clamp(36.0, 86.0);
    let icon_box = (tile_size * 0.46).round().clamp(34.0, 86.0);
    let icon_glyph = (tile_size * 0.26).round().clamp(18.0, 46.0);
    let thumb_req_px = (tile_size * 1.15).round().clamp(64.0, 224.0) as i32;
    let mut thumbs: Vec<Option<std::sync::Arc<gpui_kit::RenderImage>>> =
        Vec::with_capacity(visible_items.len());
    for (_, entry, _) in &visible_items {
        let thumb = if entry.is_dir() {
            if icon_style.uses_system_folder_icons() {
                ws.get_or_request_entry_icon(entry, 48)
            } else {
                None
            }
        } else if let Some(local) = entry.location.as_local_path() {
            ws.get_or_request_thumbnail(
                local,
                entry.modified_secs,
                thumb_req_px,
                icon_style.uses_system_file_icons(),
            )
        } else if icon_style.uses_system_file_icons() {
            ws.get_or_request_entry_icon(entry, 48)
        } else {
            None
        };
        thumbs.push(thumb);
    }

    range
        .map(|row_idx| {
            let start = row_idx * cols;
            let end = (start + cols).min(total);

            h_flex()
                .w_full()
                .h(px(row_h))
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .children((start..end).filter_map(|vis_idx| {
                    let offset = vis_idx.checked_sub(first_idx)?;
                    let (_, entry, selected) = visible_items.get(offset)?;
                    let thumb = thumbs.get(offset).cloned().flatten();
                    let (icon, icon_hex) = file_kind_visual(entry.kind, p);
                    let local_path = entry
                        .location
                        .as_local_path()
                        .map(|path| path.to_path_buf());
                    let is_cut = local_path.as_ref().is_some_and(|path| ws.is_path_cut(path));
                    let is_dir = entry.is_dir();
                    let name: SharedString = entry.name.clone().into();
                    let sub: SharedString = if is_dir {
                        "Folder".into()
                    } else if let Some(bytes) = entry.size {
                        format_size(bytes, unit).into()
                    } else {
                        entry.type_label.clone().into()
                    };

                    let drag_payload =
                        build_drag_payload(ws, side, local_path.as_ref(), &entry.name);
                    let archive_drag_payload = build_archive_drag_payload(ws, side, entry);
                    let drop_dir_int = if is_dir { local_path.clone() } else { None };
                    let drop_dir_ext = drop_dir_int.clone();
                    let drop_dir_arch = drop_dir_int.clone();

                    let visual = if let Some(render_img) = thumb {
                        let (bw, bh) = if is_dir {
                            (folder_box, folder_box)
                        } else {
                            (thumb_box_w, thumb_box_h)
                        };
                        div()
                            .w(px(bw))
                            .h(px(bh))
                            .flex()
                            .items_center()
                            .justify_center()
                            .overflow_hidden()
                            .rounded(px(RADIUS_CONTROL))
                            .child(img(render_img).size_full().object_fit(ObjectFit::Contain))
                            .into_any_element()
                    } else {
                        div()
                            .w(px(icon_box))
                            .h(px(icon_box))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_CONTROL))
                            .bg(soft_tint(icon_hex, 0.14))
                            .child(Icon::new(icon).size(px(icon_glyph)).text_color(if is_cut {
                                solid(p.text_muted)
                            } else {
                                solid(icon_hex)
                            }))
                            .into_any_element()
                    };

                    let selected_val = *selected;
                    Some(
                        v_flex()
                            .id((
                                match side {
                                    PaneSide::Left => "grid-tile-l",
                                    PaneSide::Right => "grid-tile-r",
                                },
                                vis_idx,
                            ))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .p_2()
                            .gap_1p5()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_ROW))
                            .cursor_pointer()
                            .bg(if selected_val {
                                soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 })
                            } else {
                                p.card_bg()
                            })
                            .border_1()
                            .border_color(if selected_val {
                                solid(p.accent_primary)
                            } else {
                                p.border_cut()
                            })
                            .hover(move |s| {
                                if selected_val {
                                    s
                                } else {
                                    s.bg(p.card_hover_bg()).border_color(solid(p.border))
                                }
                            })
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
                                        style.border_color(solid(p.accent_primary))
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
                                    style.border_color(solid(p.accent_primary))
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
                                    style.border_color(solid(p.accent_primary))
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
                            .child(visual)
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_center()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(if is_cut {
                                        solid(p.text_muted)
                                    } else {
                                        solid(p.text_primary)
                                    })
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(solid(p.text_muted))
                                    .child(sub),
                            ),
                    )
                }))
                .children((end..start + cols).map(|_| div().flex_1().min_w_0()))
                .into_any_element()
        })
        .collect()
}
