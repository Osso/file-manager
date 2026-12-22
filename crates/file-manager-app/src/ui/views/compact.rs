//! Virtualized Compact list and shared entry name.

use super::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;

/// Renders a high-density Compact virtualized list (`24px` rows + Drag & Drop), with group
/// header rows when grouped (never in the Columns middle column).
pub fn render_compact_view(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let Some(tab) = ws.active_tab() else {
        return div().size_full().into_any_element();
    };
    let model = &tab.model.pane;
    let content = if model.details_rows.is_empty() {
        let filtered = !model.quick_filter.trim().is_empty();
        render_empty_state(model.loading, model.error.clone(), filtered, p, cx).into_any_element()
    } else {
        render_compact_list(ws, &tab.ui.scroll_handle, model, p, cx).into_any_element()
    };
    pane_canvas(model, p, cx).child(content).into_any_element()
}

/// The model's rows in a virtual list, with marquee selection.
fn render_compact_list(
    ws: &Workspace,
    scroll_handle: &gpui_kit::UniformListScrollHandle,
    model: &file_manager_core::PaneModel,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let style = CompactRowStyle {
        p,
        height: ws.compact_row_height(),
        narrow: model.view_mode.for_location(&model.location) == ViewMode::Columns,
    };
    let drag_selection = drag::DragSelection::new(model);
    let row_count = model.details_rows.len();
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
                "compact-list",
                row_count,
                cx.processor(move |this, range: Range<usize>, _window, cx| {
                    render_compact_rows(this, range, &drag_selection, style, cx)
                }),
            )
            .track_scroll(scroll_handle)
            .size_full(),
        )
        .when_some(ws.active_marquee_rect(), |el, (l, t, w, h)| {
            el.child(render_marquee_overlay(l, t, w, h, p))
        })
}

fn render_compact_rows(
    ws: &Workspace,
    range: Range<usize>,
    drag_selection: &drag::DragSelection,
    style: CompactRowStyle,
    cx: &mut Context<Workspace>,
) -> Vec<gpui_kit::AnyElement> {
    range
        .filter_map(|display_idx| {
            let model = &ws.active_tab()?.model.pane;
            match *model.details_rows.get(display_idx)? {
                DetailsDisplayRow::GroupHeader { label, count } => {
                    Some(render_group_header(ws, label, count, style.height, style.p))
                }
                DetailsDisplayRow::Entry(vis_idx) => {
                    render_compact_entry_row(ws, drag_selection, vis_idx, style, cx)
                }
            }
        })
        .collect()
}

#[derive(Clone, Copy)]
struct CompactRowStyle {
    p: Palette,
    height: f32,
    narrow: bool,
}

/// The row of visible entry `vis_idx`; in the Columns view (`narrow`) it has no size.
fn render_compact_entry_row(
    ws: &Workspace,
    drag_selection: &drag::DragSelection,
    vis_idx: usize,
    style: CompactRowStyle,
    cx: &mut Context<Workspace>,
) -> Option<gpui_kit::AnyElement> {
    let p = style.p;
    let model = &ws.active_tab()?.model.pane;
    let entry = model.visible_entry(vis_idx)?;
    let selected = model.selection.contains(vis_idx);
    let is_cursor = model.selection.cursor == Some(vis_idx);
    let sys_icon = ws.get_or_request_entry_icon(entry, 32);
    let drop_dir = entry
        .location
        .as_local_path()
        .filter(|_| entry.is_dir())
        .map(|path| path.to_path_buf());

    let motion = ItemMotionTarget::row(vis_idx, selected, p, cx);
    let row = compact_row_frame(vis_idx, selected, is_cursor, p, cx)
        .map(|el| item_motion(el, ws, motion, cx))
        .map(|el| entry_drag_source(el, drag_selection, entry, selected, p))
        .when_some(drop_dir, |el, dir| {
            folder_drop_target(
                el,
                dir,
                move |style| style.bg(soft_tint(p.accent_primary, 0.22)),
                cx,
            )
        })
        .map(|el| entry_click_handlers(el, vis_idx, &entry, selected, cx))
        .child(render_compact_entry_name(ws, entry, sys_icon, p, cx))
        .when(!style.narrow, |el| {
            el.child(compact_size_label(ws, entry, p))
        });

    Some(compact_row_gutter(row.test_support(), style).into_any_element())
}

/// The entry's size, right of its name outside the Columns view.
fn compact_size_label(
    ws: &Workspace,
    entry: &file_manager_core::FileEntry,
    p: Palette,
) -> impl IntoElement {
    let size = format_entry_size(entry, ws.settings.size_unit).unwrap_or_default();
    div()
        .text_size(ws.ui_px(13.))
        .text_color(solid(p.text_muted))
        .child(size)
}

/// The full-width slot around a row; outside the Columns view (`narrow`) its right gutter
/// leaves room to start a marquee.
fn compact_row_gutter(row: impl IntoElement, style: CompactRowStyle) -> gpui_kit::Div {
    div()
        .w_full()
        .h(px(style.height))
        .pl(px(6.))
        .pr(px(if style.narrow {
            6.
        } else {
            LIST_MARQUEE_GUTTER_PX
        }))
        .bg(style.p.row_outer_bg())
        .child(row)
}

/// The row of entry `vis_idx` without its content: tinted when selected, outlined under the
/// cursor, highlighted on hover otherwise.
fn compact_row_frame(
    vis_idx: usize,
    selected: bool,
    is_cursor: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    h_flex()
        .id(("cmp-row", vis_idx))
        .w_full()
        .h_full()
        .px_2p5()
        .gap_2()
        .items_center()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(if selected {
            soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 })
        } else {
            p.row_even_bg()
        })
        .when(is_cursor && !selected, |el| {
            el.border_1().border_color(solid(p.accent_primary))
        })
}

pub(in crate::ui) fn render_compact_entry_name(
    ws: &Workspace,
    entry: &file_manager_core::FileEntry,
    sys_icon: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    p: Palette,
    cx: &App,
) -> impl IntoElement {
    let (icon, icon_hex) = file_kind_visual(entry.kind, p);
    let icon_px = (15.0 * ws.ui_scale_factor()).round().clamp(12.0, 22.0);
    let is_cut = entry
        .location
        .as_local_path()
        .is_some_and(|path| is_path_cut(path, cx));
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
            crate::ui::file_name_label(entry.name.clone())
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(solid(if is_cut { p.text_muted } else { p.text_primary })),
        )
}
