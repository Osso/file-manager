//! Virtualized thumbnail grid and tiles.

use std::rc::Rc;

use super::*;
use crate::ui::workspace::PaneUiState;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{ListOffset, list};

/// Renders a virtualized Grid of flat tiles with freedesktop thumbnails.
pub fn render_grid_view(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = ws.palette();
    let Some(tab) = ws.active_tab() else {
        return div().size_full().into_any_element();
    };
    let model = &tab.model.pane;
    let pane_ui = &tab.ui;
    let total = model.filtered_indices.len();
    let is_loading = model.loading;
    let error = model.error.clone();
    let pane_dir = model
        .location
        .as_local_path()
        .map(|path| path.to_path_buf());
    let cols = ws.grid_view_columns();
    let group_by = model.group_by;
    let row_count = total.div_ceil(cols);
    let list_id = "grid-list";

    v_flex()
        .size_full()
        .bg(p.canvas_bg())
        .overflow_hidden()
        .when_some(pane_dir, |el, dir| {
            folder_drop_target(
                el,
                dir,
                move |style| style.border_1().border_color(solid(p.accent_primary)),
                cx,
            )
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                if !window.default_prevented() {
                    this.open_pane_bg_context_menu(ev, cx);
                }
            }),
        )
        .child(if total == 0 {
            render_empty_state(is_loading, error, !model.quick_filter.trim().is_empty(), p)
                .into_any_element()
        } else if group_by != GroupBy::None {
            render_grouped_grid(ws, pane_ui, model.build_grid_display_rows(cols), cx)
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
                        this.begin_marquee_selection(ev, window, cx);
                    }),
                )
                .child(
                    uniform_list(
                        list_id,
                        row_count,
                        cx.processor(move |this, range: Range<usize>, _window, cx| {
                            render_grid_rows(this, cols, range, cx)
                        }),
                    )
                    .track_scroll(&pane_ui.scroll_handle)
                    .size_full(),
                )
                .when_some(ws.active_marquee_rect(), |el, (l, t, w, h)| {
                    el.child(render_marquee_overlay(l, t, w, h, p))
                })
                .into_any_element()
        })
        .into_any_element()
}

/// Grouped Grid: group header rows and tile rows in a virtual list.
fn render_grouped_grid(
    ws: &Workspace,
    pane_ui: &PaneUiState,
    rows: Vec<GridDisplayRow>,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let row_h = ws.grid_row_height();
    let state = pane_ui.grouped_grid.clone();
    let rows = Rc::new(rows);
    if **pane_ui.grouped_grid_rows.borrow() != *rows {
        // New rows need measuring; keep the scroll position, as the uniform lists do.
        let top = state.logical_scroll_top();
        state.reset_with_uniform_height(rows.len(), px(row_h));
        state.scroll_to(ListOffset {
            item_ix: top.item_ix.min(rows.len().saturating_sub(1)),
            offset_in_item: top.offset_in_item,
        });
        *pane_ui.grouped_grid_rows.borrow_mut() = rows.clone();
    }
    let cols = ws.grid_view_columns();
    let icon_dimensions =
        grid_icon_dimensions(f32::from(ws.settings.grid_item_size.clamp(80, 180)));
    list(
        state,
        cx.processor(move |this, ix: usize, _window, cx| {
            render_grouped_grid_row(this, &rows[ix], ix, cols, row_h, icon_dimensions, cx)
        }),
    )
    .size_full()
    .py_1()
}

fn render_grouped_grid_row(
    ws: &Workspace,
    row: &GridDisplayRow,
    ix: usize,
    cols: usize,
    row_h: f32,
    icon_dimensions: GridIconDimensions,
    cx: &mut Context<Workspace>,
) -> gpui_kit::AnyElement {
    let p = ws.palette();
    match row {
        GridDisplayRow::GroupHeader { label, count } => {
            let header_text: SharedString = format!("{} ({count})", label.to_uppercase()).into();
            h_flex()
                .id(("grid-group-header", ix))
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
            let Some(model) = ws.active_tab().map(|t| &t.model.pane) else {
                return div().into_any_element();
            };
            let pad_count = cols.saturating_sub(vis_indices.len());
            h_flex()
                .w_full()
                .h(px(row_h))
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .children(vis_indices.iter().filter_map(|&vis_idx| {
                    let entry = model.visible_entry(vis_idx)?.clone();
                    let selected = model.selection.contains(vis_idx);
                    Some(render_grouped_grid_tile(
                        ws,
                        vis_idx,
                        &entry,
                        selected,
                        icon_dimensions,
                        cx,
                    ))
                }))
                .children((0..pad_count).map(|_| div().flex_1().min_w_0()))
                .into_any_element()
        }
    }
}

fn render_grid_rows(
    ws: &mut Workspace,
    cols: usize,
    range: Range<usize>,
    cx: &mut Context<Workspace>,
) -> Vec<gpui_kit::AnyElement> {
    // Collect visible entries for this range first so we can query/enqueue thumbnails cleanly.
    let total = ws
        .active_tab()
        .map(|t| t.model.pane.filtered_indices.len())
        .unwrap_or(0);
    if total == 0 {
        return Vec::new();
    }

    let first_idx = range.start * cols;
    let last_idx = (range.end * cols).min(total);
    let mut visible_items = Vec::with_capacity(last_idx.saturating_sub(first_idx));
    if let Some(tab) = ws.active_tab() {
        let model = &tab.model.pane;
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
    let dimensions = GridTileDimensions {
        icon: grid_icon_dimensions(tile_size),
        thumb_box_w: (tile_size * 0.72).round().clamp(48.0, 148.0),
        thumb_box_h: (tile_size * 0.56).round().clamp(38.0, 114.0),
        folder_box: (tile_size * 0.46).round().clamp(36.0, 86.0),
    };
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
                    Some(render_grid_tile(
                        ws,
                        GridTile {
                            vis_idx,
                            entry,
                            selected: *selected,
                            thumb,
                        },
                        dimensions,
                        cx,
                    ))
                }))
                .children((end..start + cols).map(|_| div().flex_1().min_w_0()))
                .into_any_element()
        })
        .collect()
}

#[derive(Clone, Copy)]
struct GridIconDimensions {
    box_px: f32,
    glyph_px: f32,
}

#[derive(Clone, Copy)]
struct GridTileDimensions {
    icon: GridIconDimensions,
    thumb_box_w: f32,
    thumb_box_h: f32,
    folder_box: f32,
}

fn grid_entry_subtitle(
    entry: &file_manager_core::FileEntry,
    unit: file_manager_core::SizeUnit,
) -> SharedString {
    if entry.is_dir() {
        "Folder".into()
    } else if let Some(bytes) = entry.size {
        format_size(bytes, unit).into()
    } else {
        entry.type_label.clone().into()
    }
}

fn render_grid_fallback_icon(
    icon: LucideIcon,
    icon_hex: u32,
    dimensions: GridIconDimensions,
    is_cut: bool,
    p: Palette,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    div()
        .w(px(dimensions.box_px))
        .h(px(dimensions.box_px))
        .flex()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius)
        .bg(soft_tint(icon_hex, 0.14))
        .child(
            Icon::new(icon)
                .size(px(dimensions.glyph_px))
                .text_color(if is_cut {
                    solid(p.text_muted)
                } else {
                    solid(icon_hex)
                }),
        )
}

fn render_grouped_grid_tile(
    ws: &Workspace,
    vis_idx: usize,
    entry: &file_manager_core::FileEntry,
    selected_val: bool,
    icon_dimensions: GridIconDimensions,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let p = ws.palette();
    let unit = ws.settings.size_unit;
    let (icon, icon_hex) = file_kind_visual(entry.kind, p);
    let local_path = entry.location.as_local_path().map(PathBuf::from);
    let is_cut = local_path.as_ref().is_some_and(|path| ws.is_path_cut(path));
    let name: SharedString = entry.name.clone().into();
    let sub = grid_entry_subtitle(entry, unit);
    let visual = render_grid_fallback_icon(icon, icon_hex, icon_dimensions, is_cut, p, cx);
    v_flex()
        .id(("grid-grp", vis_idx))
        .flex_1()
        .min_w_0()
        .h_full()
        .p_2()
        .gap_1p5()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius_lg)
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
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                this.handle_entry_left_click(vis_idx, ev, window, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                window.prevent_default();
                this.handle_entry_right_click(vis_idx, ev, cx);
            }),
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
        )
}

struct GridTile<'a> {
    vis_idx: usize,
    entry: &'a file_manager_core::FileEntry,
    selected: bool,
    thumb: Option<std::sync::Arc<gpui_kit::RenderImage>>,
}

fn render_grid_tile(
    ws: &Workspace,
    tile: GridTile<'_>,
    dimensions: GridTileDimensions,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let p = ws.palette();
    let unit = ws.settings.size_unit;
    let GridTile {
        vis_idx,
        entry,
        selected: selected_val,
        thumb,
    } = tile;
    let (icon, icon_hex) = file_kind_visual(entry.kind, p);
    let local_path = entry
        .location
        .as_local_path()
        .map(|path| path.to_path_buf());
    let is_cut = local_path.as_ref().is_some_and(|path| ws.is_path_cut(path));
    let is_dir = entry.is_dir();
    let name: SharedString = entry.name.clone().into();
    let sub = grid_entry_subtitle(entry, unit);

    let drop_dir = if is_dir { local_path.clone() } else { None };

    let visual = if let Some(render_img) = thumb {
        let (bw, bh) = if is_dir {
            (dimensions.folder_box, dimensions.folder_box)
        } else {
            (dimensions.thumb_box_w, dimensions.thumb_box_h)
        };
        div()
            .w(px(bw))
            .h(px(bh))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(cx.theme().radius)
            .child(img(render_img).size_full().object_fit(ObjectFit::Contain))
            .into_any_element()
    } else {
        render_grid_fallback_icon(icon, icon_hex, dimensions.icon, is_cut, p, cx).into_any_element()
    };

    v_flex()
        .id(("grid-tile", vis_idx))
        .flex_1()
        .min_w_0()
        .h_full()
        .p_2()
        .gap_1p5()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius_lg)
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
        .map(|el| entry_drag_source(el, ws, entry, p))
        .when_some(drop_dir, |el, dir| {
            folder_drop_target(
                el,
                dir,
                move |style| style.border_color(solid(p.accent_primary)),
                cx,
            )
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                this.handle_entry_left_click(vis_idx, ev, window, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                window.prevent_default();
                this.handle_entry_right_click(vis_idx, ev, cx);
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
        )
}

fn grid_icon_dimensions(tile_size: f32) -> GridIconDimensions {
    const ICON_BOX_FRACTION: f32 = 0.46;
    const ICON_GLYPH_FRACTION: f32 = 0.26;
    GridIconDimensions {
        box_px: (tile_size * ICON_BOX_FRACTION).round().clamp(34.0, 86.0),
        glyph_px: (tile_size * ICON_GLYPH_FRACTION).round().clamp(18.0, 46.0),
    }
}
