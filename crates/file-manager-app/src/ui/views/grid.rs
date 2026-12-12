//! Virtualized thumbnail grid and tiles.

use std::path::Path;
use std::rc::Rc;

use super::*;
use crate::ui::workspace::PaneUiState;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{ListOffset, list};

/// Renders a virtualized Grid of flat tiles with freedesktop thumbnails.
pub fn render_grid_view(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = ws.palette();
    let Some(tab) = ws.active_tab() else {
        return div().size_full().into_any_element();
    };
    let model = &tab.model.pane;
    let grid = (!model.filtered_indices.is_empty()).then(|| GridRows::new(ws, model, p));
    let columns = grid
        .as_ref()
        .map_or_else(|| ws.grid_view_columns(), |grid| grid.cols);
    let content = match grid {
        Some(grid) if model.group_by != GroupBy::None => {
            render_grouped_grid(ws, &tab.ui, model, grid, cx).into_any_element()
        }
        Some(grid) => render_flat_grid(ws, &tab.ui, model, grid, cx).into_any_element(),
        None => {
            let filtered = !model.quick_filter.trim().is_empty();
            render_empty_state(model.loading, model.error.clone(), filtered, p).into_any_element()
        }
    };
    let workspace = cx.entity();
    pane_canvas(model, p, cx)
        .child(content)
        .on_prepaint(move |_, window, cx| {
            // Both lists have their new bounds now. Rebuild only when the row wrap changed.
            if workspace.read(cx).grid_view_columns() != columns {
                window.request_animation_frame();
            }
        })
        .into_any_element()
}

/// Palette, layout and drag selection shared by every row in this render.
struct GridRows {
    palette: Palette,
    cols: usize,
    height: f32,
    dimensions: GridTileDimensions,
    selection: drag::DragSelection,
}

impl GridRows {
    fn new(ws: &Workspace, model: &file_manager_core::PaneModel, palette: Palette) -> Self {
        Self {
            palette,
            cols: ws.grid_view_columns(),
            height: ws.grid_row_height(),
            dimensions: grid_tile_dimensions(ws),
            selection: drag::DragSelection::new(model),
        }
    }
}

/// Ungrouped Grid: rows of tiles with marquee selection.
fn render_flat_grid(
    ws: &Workspace,
    pane_ui: &PaneUiState,
    model: &file_manager_core::PaneModel,
    grid: GridRows,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = grid.palette;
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
                "grid-list",
                model.filtered_indices.len().div_ceil(grid.cols),
                cx.processor(move |this, range: Range<usize>, _window, cx| {
                    render_grid_rows(this, &grid, range, cx)
                }),
            )
            .track_scroll(&pane_ui.scroll_handle)
            .size_full(),
        )
        .when_some(ws.active_marquee_rect(), |el, (l, t, w, h)| {
            el.child(render_marquee_overlay(l, t, w, h, p))
        })
}

/// Grouped Grid: group header rows and tile rows in a virtual list.
fn render_grouped_grid(
    ws: &Workspace,
    pane_ui: &PaneUiState,
    model: &file_manager_core::PaneModel,
    grid: GridRows,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let cols = grid.cols;
    let state = pane_ui.grouped_grid.clone();
    if !model.grouped_grid_matches(&pane_ui.grouped_grid_rows.borrow(), cols) {
        let rows = model.build_grid_display_rows(cols);
        // New rows need measuring; keep the scroll position, as the uniform lists do.
        let top = state.logical_scroll_top();
        state.reset_with_uniform_height(rows.len(), px(grid.height));
        state.scroll_to(ListOffset {
            item_ix: top.item_ix.min(rows.len().saturating_sub(1)),
            offset_in_item: top.offset_in_item,
        });
        *pane_ui.grouped_grid_rows.borrow_mut() = Rc::new(rows);
    }
    let rows = pane_ui.grouped_grid_rows.borrow().clone();
    list(
        state,
        cx.processor(move |this, ix: usize, _window, cx| {
            render_grouped_grid_row(this, &rows[ix], ix, &grid, cx)
        }),
    )
    .size_full()
    .py_1()
}

fn render_grouped_grid_row(
    ws: &mut Workspace,
    row: &GridDisplayRow,
    ix: usize,
    grid: &GridRows,
    cx: &mut Context<Workspace>,
) -> gpui_kit::AnyElement {
    let p = grid.palette;
    match row {
        GridDisplayRow::GroupHeader { label, count } => {
            let header_text: SharedString = format!("{} ({count})", label.to_uppercase()).into();
            h_flex()
                .id(("grid-group-header", ix))
                .w_full()
                .h(ws.ui_px(28.))
                .px_3()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(ws.ui_px(11.))
                        .font_semibold()
                        .text_color(solid(p.accent_primary))
                        .child(header_text),
                )
                .child(div().flex_1().h(px(1.)).bg(p.border_cut()))
                .into_any_element()
        }
        GridDisplayRow::Entries(vis_indices) => {
            render_tile_row(ws, vis_indices.iter().copied(), grid, cx)
        }
    }
}

fn render_grid_rows(
    ws: &mut Workspace,
    grid: &GridRows,
    range: Range<usize>,
    cx: &mut Context<Workspace>,
) -> Vec<gpui_kit::AnyElement> {
    let total = ws
        .active_tab()
        .map(|t| t.model.pane.filtered_indices.len())
        .unwrap_or(0);
    let cols = grid.cols;
    range
        .map(|row_idx| {
            let start = row_idx * cols;
            let end = (start + cols).min(total);
            render_tile_row(ws, start..end, grid, cx)
        })
        .collect()
}

/// One row of tiles for the visible indices `vis_indices`, padded to `cols` cells. Thumbnails
/// are requested here, so only rows on screen load them.
fn render_tile_row(
    ws: &mut Workspace,
    vis_indices: impl Iterator<Item = usize>,
    grid: &GridRows,
    cx: &mut Context<Workspace>,
) -> gpui_kit::AnyElement {
    let items = tile_row_items(ws, vis_indices);
    let pad_count = grid.cols.saturating_sub(items.len());
    let tiles: Vec<_> = items
        .into_iter()
        .map(|(vis_idx, entry, selected, is_cursor)| {
            let thumb = grid_tile_thumbnail(ws, &entry, grid.dimensions.thumb_request_px);
            let tile = GridTile {
                vis_idx,
                entry: &entry,
                selected,
                is_cursor,
                thumb,
            };
            render_grid_tile(ws, tile, grid, cx)
        })
        .collect();
    h_flex()
        .w_full()
        .h(px(grid.height))
        .px_3()
        .py_1p5()
        .gap_2()
        .items_center()
        .children(tiles)
        .children((0..pad_count).map(|_| div().flex_1().min_w_0()))
        .into_any_element()
}

/// The entry, selected and cursor flags of each visible index of the active pane.
fn tile_row_items(
    ws: &Workspace,
    vis_indices: impl Iterator<Item = usize>,
) -> Vec<(usize, file_manager_core::FileEntry, bool, bool)> {
    let Some(tab) = ws.active_tab() else {
        return Vec::new();
    };
    let model = &tab.model.pane;
    vis_indices
        .filter_map(|vis_idx| {
            let entry = model.visible_entry(vis_idx)?.clone();
            let selected = model.selection.contains(vis_idx);
            let is_cursor = model.selection.cursor == Some(vis_idx);
            Some((vis_idx, entry, selected, is_cursor))
        })
        .collect()
}

/// The cached thumbnail (files) or theme icon for `entry`, requested when missing. `None`
/// means the tile draws its fallback glyph.
fn grid_tile_thumbnail(
    ws: &mut Workspace,
    entry: &file_manager_core::FileEntry,
    request_px: i32,
) -> Option<std::sync::Arc<gpui_kit::RenderImage>> {
    let icon_style = ws.settings.icon_style;
    if entry.is_dir() {
        if icon_style.uses_system_folder_icons() {
            ws.get_or_request_entry_icon(entry, 48)
        } else {
            None
        }
    } else if entry.location.as_local_path().is_some() {
        // The file's own picture; else (none, or still loading) its themed type icon, cached
        // apart so a refresh renews icons without decoding every picture again.
        ws.get_or_request_thumbnail(entry, request_px).or_else(|| {
            icon_style
                .uses_system_file_icons()
                .then(|| ws.get_or_request_entry_icon(entry, request_px))
                .flatten()
        })
    } else if icon_style.uses_system_file_icons() {
        ws.get_or_request_entry_icon(entry, 48)
    } else {
        None
    }
}

/// Tile geometry for the current grid item size.
fn grid_tile_dimensions(ws: &Workspace) -> GridTileDimensions {
    let tile_size = f32::from(ws.settings.grid_item_size.clamp(80, 180));
    GridTileDimensions {
        icon: grid_icon_dimensions(tile_size),
        thumb_box_w: (tile_size * 0.72).round().clamp(48.0, 148.0),
        thumb_box_h: (tile_size * 0.56).round().clamp(38.0, 114.0),
        folder_box: (tile_size * 0.46).round().clamp(36.0, 86.0),
        thumb_request_px: (tile_size * 1.15).round().clamp(64.0, 224.0) as i32,
    }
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
    thumb_request_px: i32,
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

struct GridTile<'a> {
    vis_idx: usize,
    entry: &'a file_manager_core::FileEntry,
    selected: bool,
    is_cursor: bool,
    thumb: Option<std::sync::Arc<gpui_kit::RenderImage>>,
}

fn render_grid_tile(
    ws: &Workspace,
    tile: GridTile<'_>,
    grid: &GridRows,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let p = grid.palette;
    let (entry, vis_idx) = (tile.entry, tile.vis_idx);
    let local_path = entry.location.as_local_path();
    let is_cut = local_path.is_some_and(|path| is_path_cut(path, cx));
    let is_dir = entry.is_dir();
    let drop_dir = local_path.filter(|_| is_dir).map(Path::to_path_buf);

    let visual = match tile.thumb {
        Some(render_img) => {
            render_grid_thumbnail(render_img, is_dir, grid.dimensions, cx).into_any_element()
        }
        None => {
            let (icon, icon_hex) = file_kind_visual(entry.kind, p);
            render_grid_fallback_icon(icon, icon_hex, grid.dimensions.icon, is_cut, p, cx)
                .into_any_element()
        }
    };

    grid_tile_frame(vis_idx, tile.selected, tile.is_cursor, p, cx)
        .map(|el| entry_drag_source(el, &grid.selection, entry, tile.selected, p))
        .when_some(drop_dir, |el, dir| {
            folder_drop_target(
                el,
                dir,
                move |style| style.border_color(solid(p.accent_primary)),
                cx,
            )
        })
        .map(|el| entry_click_handlers(el, vis_idx, cx))
        .child(visual)
        .child(grid_tile_name(entry.name.clone().into(), is_cut, p))
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child(grid_entry_subtitle(entry, ws.settings.size_unit)),
        )
}

/// The tile's name, centred, muted for an item cut to the clipboard.
fn grid_tile_name(name: SharedString, is_cut: bool, p: Palette) -> impl IntoElement {
    let color = if is_cut { p.text_muted } else { p.text_primary };
    crate::ui::file_name_label(name)
        .w_full()
        .text_center()
        .text_xs()
        .font_medium()
        .text_color(solid(color))
}

/// The tile of entry `vis_idx` without its content: tinted when selected, outlined when
/// selected or under the cursor, highlighted on hover otherwise.
fn grid_tile_frame(
    vis_idx: usize,
    selected: bool,
    is_cursor: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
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
        .bg(if selected {
            soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 })
        } else {
            p.card_bg()
        })
        .border_1()
        .border_color(if selected || is_cursor {
            solid(p.accent_primary)
        } else {
            p.border_cut()
        })
        .hover(move |s| {
            if selected {
                s
            } else {
                s.bg(p.card_hover_bg()).border_color(solid(p.border))
            }
        })
}

/// A thumbnail fitted in the folder box (square) or the file box.
fn render_grid_thumbnail(
    render_img: std::sync::Arc<gpui_kit::RenderImage>,
    is_dir: bool,
    dimensions: GridTileDimensions,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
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
}

fn grid_icon_dimensions(tile_size: f32) -> GridIconDimensions {
    const ICON_BOX_FRACTION: f32 = 0.46;
    const ICON_GLYPH_FRACTION: f32 = 0.26;
    GridIconDimensions {
        box_px: (tile_size * ICON_BOX_FRACTION).round().clamp(34.0, 86.0),
        glyph_px: (tile_size * ICON_GLYPH_FRACTION).round().clamp(18.0, 46.0),
    }
}
