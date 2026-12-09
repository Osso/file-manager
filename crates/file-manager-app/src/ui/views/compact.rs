//! Virtualized Compact list and shared entry name.

use super::*;

/// Renders a high-density Compact virtualized list (`24px` rows + Drag & Drop).
pub fn render_compact_view(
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
    let is_loading = model.loading;
    let narrow = model.view_mode.for_location(&model.location) == ViewMode::Columns;
    let row_count = if narrow && is_loading {
        0
    } else {
        model.filtered_indices.len()
    };
    let error = model.error.clone();
    let pane_dir = model
        .location
        .as_local_path()
        .map(|path| path.to_path_buf());
    let list_id = match side {
        PaneSide::Left => "compact-list-left",
        PaneSide::Right => "compact-list-right",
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
                            render_compact_rows(this, side, range, cx)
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

fn render_compact_rows(
    ws: &mut Workspace,
    side: PaneSide,
    range: Range<usize>,
    cx: &mut Context<Workspace>,
) -> Vec<gpui_kit::AnyElement> {
    let p = ws.palette();
    let unit = ws.settings.size_unit;
    let compact_row_h = ws.compact_row_height();
    let narrow = ws.active_tab().is_some_and(|tab| {
        let pane = tab.model.pane(side);
        pane.view_mode.for_location(&pane.location) == ViewMode::Columns
    });

    let mut visible_items = Vec::with_capacity(range.len());
    if let Some(tab) = ws.active_tab() {
        let model = tab.model.pane(side);
        for vis_idx in range {
            if let Some(entry) = model.visible_entry(vis_idx) {
                visible_items.push((vis_idx, entry.clone(), model.selection.contains(vis_idx)));
            }
        }
    }

    let mut sys_icons = Vec::with_capacity(visible_items.len());
    for (_, entry, _) in &visible_items {
        sys_icons.push(ws.get_or_request_entry_icon(entry, 32));
    }

    visible_items
        .into_iter()
        .zip(sys_icons)
        .map(|((vis_idx, entry, selected), sys_icon)| {
            let local_path = entry
                .location
                .as_local_path()
                .map(|path| path.to_path_buf());
            let size: SharedString = entry
                .size
                .map(|b| format_size(b, unit))
                .unwrap_or_default()
                .into();
            let drag_payload = build_drag_payload(ws, side, local_path.as_ref(), &entry.name);
            let archive_drag_payload = build_archive_drag_payload(ws, side, &entry);

            let row = h_flex()
                .id((
                    match side {
                        PaneSide::Left => "cmp-row-l",
                        PaneSide::Right => "cmp-row-r",
                    },
                    vis_idx,
                ))
                .w_full()
                .h_full()
                .px_2p5()
                .gap_2()
                .items_center()
                .rounded(px(RADIUS_CONTROL))
                .cursor_pointer()
                .bg(if selected {
                    soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 })
                } else {
                    p.row_even_bg()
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
                .child(render_compact_entry_name(ws, &entry, sys_icon))
                .when(!narrow, |el| {
                    el.child(
                        div()
                            .text_size(ws.ui_px(13.))
                            .text_color(solid(p.text_muted))
                            .child(size),
                    )
                });

            div()
                .w_full()
                .h(px(compact_row_h))
                .pl(px(6.))
                .pr(px(if narrow { 6. } else { LIST_MARQUEE_GUTTER_PX }))
                .bg(p.row_outer_bg())
                .child(row)
                .into_any_element()
        })
        .collect()
}

pub(in crate::ui) fn render_compact_entry_name(
    ws: &Workspace,
    entry: &file_manager_core::FileEntry,
    sys_icon: Option<std::sync::Arc<gpui_kit::RenderImage>>,
) -> impl IntoElement {
    let p = ws.palette();
    let (icon, icon_hex) = file_kind_visual(entry.kind, p);
    let icon_px = (15.0 * ws.ui_scale_factor()).round().clamp(12.0, 22.0);
    let is_cut = entry
        .location
        .as_local_path()
        .is_some_and(|path| ws.is_path_cut(path));
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(render_row_entry_icon(
            sys_icon,
            RowIconAppearance {
                fallback_icon: icon,
                icon_hex,
                px_size: icon_px,
                small: false,
                is_hidden: entry.is_hidden(),
                is_cut,
            },
            p,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(solid(if is_cut { p.text_muted } else { p.text_primary }))
                .child(entry.name.clone()),
        )
}
