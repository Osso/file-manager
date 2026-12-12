//! Virtualized Details view and column headers.

use super::*;
use crate::ui::workspace::PaneUiState;
use file_manager_core::PaneModel;
use gpui_kit::Div;
use gpui_kit::component::ActiveTheme as _;

/// Renders the virtualized tabular Details view (`28px` uniform rows + Drag & Drop).
pub fn render_details_view(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let Some(tab) = ws.active_tab() else {
        return div().size_full().into_any_element();
    };
    let model = &tab.model.pane;
    pane_canvas(model, p, cx)
        .child(render_details_header(
            ws,
            &details_layout(ws),
            model.sort,
            p,
            cx,
        ))
        .child(render_details_body(ws, model, &tab.ui, p, cx))
        .into_any_element()
}

/// The column layout for the pane's measured width.
fn details_layout(ws: &Workspace) -> DetailsColumnLayout {
    let (col_name_w, col_mod_w, col_type_w, col_size_w) = ws.details_column_widths();
    compute_details_column_layout(
        ws.measured_pane_width(),
        col_name_w,
        col_mod_w,
        col_type_w,
        col_size_w,
    )
}

/// The rows, or the loading, error or empty notice when there are none.
fn render_details_body(
    ws: &Workspace,
    model: &PaneModel,
    pane_ui: &PaneUiState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::AnyElement {
    let row_count = model.details_rows.len();
    if row_count == 0 {
        let filtered = !model.quick_filter.trim().is_empty();
        return render_empty_state(model.loading, model.error.clone(), filtered, p)
            .into_any_element();
    }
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
        .child(render_details_list(
            model,
            ws.measured_pane_width(),
            pane_ui,
            p,
            cx,
        ))
        .when_some(ws.active_marquee_rect(), |el, (l, t, w, h)| {
            el.child(render_marquee_overlay(l, t, w, h, p))
        })
        .into_any_element()
}

/// The virtualized rows.
fn render_details_list(
    model: &PaneModel,
    pane_w: f32,
    pane_ui: &PaneUiState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let row_count = model.details_rows.len();
    let drag_selection = drag::DragSelection::new(model);
    uniform_list(
        "details-list",
        row_count,
        cx.processor(move |this, range: Range<usize>, window, cx| {
            // The header was laid out from last frame's list width; the list
            // bounds are fresh here, so redraw once if the width moved (e.g.
            // right after switching from another view). `cx.notify()` is
            // dropped mid-draw, hence the next-frame request.
            if this.measured_pane_width() != pane_w {
                window.request_animation_frame();
            }
            render_details_rows(this, range, &drag_selection, p, cx)
        }),
    )
    .track_scroll(&pane_ui.scroll_handle)
    .size_full()
}

/// Sortable column titles with a drag handle on each visible column's right edge.
fn render_details_header(
    ws: &Workspace,
    layout: &DetailsColumnLayout,
    sort: SortSpec,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let active_divider = ws.column_resize.as_ref().map(|r| r.divider);
    let (cells, handles) = header_cells_and_handles(layout, sort, active_divider, p, cx);

    div()
        .w_full()
        .h(ws.ui_px(34.))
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
                .children(cells)
                .child(div().flex_1().h_full())
                .children(handles),
        )
}

/// The title cell of each shown column, and the resize handle on its right edge.
fn header_cells_and_handles(
    layout: &DetailsColumnLayout,
    sort: SortSpec,
    active_divider: Option<ColumnDivider>,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> (Vec<Div>, Vec<gpui_kit::AnyElement>) {
    let mut cells = Vec::new();
    let mut handles = Vec::new();
    let mut right_edge = 10.0;
    for (shown, width, label, column, divider) in header_columns(layout) {
        if !shown {
            continue;
        }
        right_edge += width;
        cells.push(render_header_cell(width, label, column, sort, p, cx));
        handles.push(
            column_resize_handle(divider, right_edge, active_divider == Some(divider), p, cx)
                .into_any_element(),
        );
    }
    (cells, handles)
}

/// Each column: whether it is shown, its width, title, sort key and right-edge divider.
fn header_columns(
    layout: &DetailsColumnLayout,
) -> [(bool, f32, &'static str, SortColumn, ColumnDivider); 4] {
    [
        (
            true,
            layout.name_w,
            "Name",
            SortColumn::Name,
            ColumnDivider::Name,
        ),
        (
            layout.show_modified,
            layout.mod_w,
            "Date Modified",
            SortColumn::Modified,
            ColumnDivider::Modified,
        ),
        (
            layout.show_type,
            layout.type_w,
            "Type",
            SortColumn::Type,
            ColumnDivider::Type,
        ),
        (
            layout.show_size,
            layout.size_w,
            "Size",
            SortColumn::Size,
            ColumnDivider::Size,
        ),
    ]
}

/// A column title of `width`, right-aligned for Size.
fn render_header_cell(
    width: f32,
    label: &'static str,
    column: SortColumn,
    sort: SortSpec,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    h_flex()
        .w(px(width))
        .h_full()
        .flex_shrink_0()
        .when(column != SortColumn::Name, |el| el.pl_2())
        .pr_2()
        .items_center()
        .child(sort_header_cell(
            label,
            column,
            sort,
            column == SortColumn::Size,
            p,
            cx,
        ))
}

fn render_details_rows(
    ws: &mut Workspace,
    range: Range<usize>,
    drag_selection: &drag::DragSelection,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Vec<gpui_kit::AnyElement> {
    let unit = ws.settings.size_unit;
    let style = DetailsRowStyle {
        p,
        unit,
        layout: details_layout(ws),
        details_row_h: ws.details_row_height(),
        details_icon_px: (16.0 * ws.ui_scale_factor()).round().clamp(13.0, 24.0),
    };

    range
        .filter_map(|display_idx| {
            let model = &ws.active_tab()?.model.pane;
            match *model.details_rows.get(display_idx)? {
                DetailsDisplayRow::GroupHeader { label, count } => Some(render_group_header(
                    ws,
                    label,
                    count,
                    style.details_row_h,
                    p,
                )),
                DetailsDisplayRow::Entry(vis_idx) => {
                    let item = DetailsEntryRow {
                        vis_idx,
                        entry: model.visible_entry(vis_idx)?.clone(),
                        selected: model.selection.contains(vis_idx),
                        is_cursor: model.selection.cursor == Some(vis_idx),
                    };
                    let sys_icon = ws.get_or_request_entry_icon(&item.entry, 32);
                    Some(render_details_entry_row(
                        drag_selection,
                        item,
                        sys_icon,
                        style,
                        cx,
                    ))
                }
            }
        })
        .collect()
}

/// Wraps a fixed-width Details header cell with a draggable left-edge column resize handle
/// (double-click any divider to reset default widths).
fn column_resize_handle(
    divider: ColumnDivider,
    boundary_x: f32,
    active: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    div()
        .id(divider_id(divider))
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
                this.begin_column_resize(divider, ev, cx);
            }),
        )
        .child(divider_grip(active, p))
}

fn divider_id(divider: ColumnDivider) -> &'static str {
    match divider {
        ColumnDivider::Name => "col-div-name",
        ColumnDivider::Modified => "col-div-mod",
        ColumnDivider::Type => "col-div-type",
        ColumnDivider::Size => "col-div-size",
    }
}

/// The divider's line: 2 px and accent-coloured while it is being dragged.
fn divider_grip(active: bool, p: Palette) -> impl IntoElement {
    let (width, color) = if active {
        (px(2.), p.accent_primary)
    } else {
        (px(1.), p.border_subtle)
    };
    div().w(width).h(px(16.)).rounded(px(1.)).bg(solid(color))
}

fn sort_header_cell(
    label: &'static str,
    column: SortColumn,
    sort: SortSpec,
    align_right: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let is_active = sort.column == column;
    let descending = sort.descending;

    h_flex()
        .id(sort_header_id(column))
        .h_full()
        .gap_1()
        .items_center()
        .overflow_hidden()
        .cursor_pointer()
        .when(align_right, |el| el.justify_end())
        .flex_1()
        .min_w_0()
        .text_xs()
        .font_medium()
        .text_color(if is_active {
            solid(p.text_primary)
        } else {
            solid(p.text_secondary)
        })
        .hover(move |s| s.text_color(solid(p.text_primary)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_sort_column(column, cx);
        }))
        .child(div().min_w_0().truncate().child(label))
        .when(is_active, |el| {
            el.child(Icon::new(sort_direction_icon(descending)).xsmall())
        })
}

fn sort_header_id(column: SortColumn) -> &'static str {
    match column {
        SortColumn::Name => "hdr-name",
        SortColumn::Modified => "hdr-mod",
        SortColumn::Type => "hdr-type",
        SortColumn::Size => "hdr-size",
    }
}

/// The chevron of the sorted column: down when descending.
fn sort_direction_icon(descending: bool) -> LucideIcon {
    if descending {
        LucideIcon::ChevronDown
    } else {
        LucideIcon::ChevronUp
    }
}

struct DetailsEntryRow {
    vis_idx: usize,
    entry: file_manager_core::FileEntry,
    selected: bool,
    is_cursor: bool,
}

#[derive(Clone, Copy)]
struct DetailsRowStyle {
    p: Palette,
    unit: file_manager_core::SizeUnit,
    layout: DetailsColumnLayout,
    details_row_h: f32,
    details_icon_px: f32,
}

fn render_details_entry_row(
    drag_selection: &drag::DragSelection,
    item: DetailsEntryRow,
    sys_icon: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    style: DetailsRowStyle,
    cx: &mut Context<Workspace>,
) -> gpui_kit::AnyElement {
    let p = style.p;
    let layout = style.layout;
    let local_path = item.entry.location.as_local_path();
    let is_cut = local_path.is_some_and(|path| is_path_cut(path, cx));
    let name_cell = render_name_cell(
        &item.entry,
        sys_icon,
        layout.name_w,
        style.details_icon_px,
        is_cut,
        p,
    );
    let row = details_row_box(drag_selection, &item, p, layout.total_cols_w, cx)
        .map(|el| entry_click_handlers(el, item.vis_idx, cx))
        .child(name_cell)
        .children(data_cells(&item.entry, style));

    h_flex()
        .w_full()
        .h(px(style.details_row_h))
        .pl(px(6.))
        .bg(p.row_outer_bg())
        .child(row)
        .into_any_element()
}

/// The row's box: zebra or selection background, the keyboard cursor's underline, the
/// entry as a drag source and, for a folder, as a drop target.
fn details_row_box(
    drag_selection: &drag::DragSelection,
    item: &DetailsEntryRow,
    p: Palette,
    cols_w: f32,
    cx: &Context<Workspace>,
) -> gpui_kit::Stateful<Div> {
    let selected = item.selected;
    let (row_bg, cursor_line) = details_row_colors(item, p);
    let drop_dir = item
        .entry
        .location
        .as_local_path()
        .filter(|_| item.entry.is_dir())
        .map(|path| path.to_path_buf());
    h_flex()
        .id(("det-row", item.vis_idx))
        .w(px(cols_w + 20.0))
        .flex_shrink_0()
        .h_full()
        .px(px(10.))
        .items_center()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(row_bg)
        .border_b_1()
        .border_color(cursor_line)
        .hover(move |s| if selected { s } else { s.bg(p.hover_bg()) })
        .map(|el| entry_drag_source(el, drag_selection, &item.entry, selected, p))
        .when_some(drop_dir, |el, dir| {
            folder_drop_target(
                el,
                dir,
                move |style| style.bg(soft_tint(p.accent_primary, 0.22)),
                cx,
            )
        })
}

/// The background (selection tint, else odd/even zebra) and the underline (accent under the
/// keyboard cursor, else none).
fn details_row_colors(item: &DetailsEntryRow, p: Palette) -> (gpui_kit::Hsla, gpui_kit::Hsla) {
    let row_bg = if item.selected {
        soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 })
    } else if item.vis_idx % 2 == 1 {
        p.row_odd_bg()
    } else {
        p.row_even_bg()
    };
    let cursor_line = if item.is_cursor {
        solid(p.accent_primary)
    } else {
        gpui_kit::transparent_black()
    };
    (row_bg, cursor_line)
}

/// The Date Modified, Type and Size cells the layout shows.
fn data_cells(entry: &file_manager_core::FileEntry, style: DetailsRowStyle) -> Vec<Div> {
    let DetailsRowStyle {
        p, unit, layout, ..
    } = style;
    let size_label = format_entry_size(entry, unit).unwrap_or_else(|| "—".to_string());
    let mut cells = Vec::new();
    if layout.show_modified {
        let modified = format_timestamp(entry.modified_secs);
        cells.push(details_cell(
            layout.mod_w,
            p.text_secondary,
            modified.into(),
        ));
    }
    if layout.show_type {
        let type_label = entry.type_label.clone();
        cells.push(details_cell(layout.type_w, p.text_muted, type_label.into()));
    }
    if layout.show_size {
        cells.push(details_cell(layout.size_w, p.text_secondary, size_label.into()).text_right());
    }
    cells
}

/// Icon, name and symlink badge, dimmed for hidden and cut entries.
fn render_name_cell(
    entry: &file_manager_core::FileEntry,
    sys_icon: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    width: f32,
    icon_px: f32,
    is_cut: bool,
    p: Palette,
) -> impl IntoElement {
    let (icon, icon_hex) = file_kind_visual(entry.kind, p);
    let is_hidden = entry.is_hidden();
    let icon_look = RowIconAppearance {
        fallback_icon: icon,
        icon_hex,
        px_size: icon_px,
        small: true,
        is_hidden,
        is_cut,
    };
    h_flex()
        .w(px(width))
        .flex_shrink_0()
        .min_w_0()
        .overflow_hidden()
        .pr_2()
        .gap_2()
        .items_center()
        .child(render_row_entry_icon(sys_icon, icon_look, p))
        .child(
            crate::ui::file_name_label(SharedString::from(entry.name.clone()))
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(solid(name_color(is_cut, is_hidden, p))),
        )
        .when(entry.flags.contains(EntryFlags::IS_SYMLINK), |el| {
            el.child(
                Icon::new(LucideIcon::Link)
                    .xsmall()
                    .text_color(solid(p.text_muted)),
            )
        })
}

/// Muted for a cut entry, secondary for a hidden one.
fn name_color(is_cut: bool, is_hidden: bool, p: Palette) -> u32 {
    if is_cut {
        p.text_muted
    } else if is_hidden {
        p.text_secondary
    } else {
        p.text_primary
    }
}

/// A fixed-width, truncating text cell of a Details row.
fn details_cell(width: f32, color: u32, text: SharedString) -> Div {
    div()
        .w(px(width))
        .flex_shrink_0()
        .overflow_hidden()
        .pl_2()
        .pr_2()
        .truncate()
        .text_xs()
        .text_color(solid(color))
        .child(text)
}
