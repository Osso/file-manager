//! Virtualized Compact list and shared entry name.

use super::*;
use gpui_kit::component::ActiveTheme as _;

/// Renders a high-density Compact virtualized list (`24px` rows + Drag & Drop), with group
/// header rows when grouped (never in the Columns middle column).
pub fn render_compact_view(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = ws.palette();
    let Some(tab) = ws.active_tab() else {
        return div().size_full().into_any_element();
    };
    let model = &tab.model.pane;
    let pane_ui = &tab.ui;
    let is_loading = model.loading;
    let narrow = model.view_mode.for_location(&model.location) == ViewMode::Columns;
    let row_count = if narrow && is_loading {
        0
    } else {
        model.details_rows.len()
    };
    let error = model.error.clone();
    let pane_dir = model
        .location
        .as_local_path()
        .map(|path| path.to_path_buf());
    let list_id = "compact-list";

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
                        this.begin_marquee_selection(ev, window, cx);
                    }),
                )
                .child(
                    uniform_list(
                        list_id,
                        row_count,
                        cx.processor(move |this, range: Range<usize>, _window, cx| {
                            render_compact_rows(this, range, cx)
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

fn render_compact_rows(
    ws: &mut Workspace,
    range: Range<usize>,
    cx: &mut Context<Workspace>,
) -> Vec<gpui_kit::AnyElement> {
    let p = ws.palette();
    let unit = ws.settings.size_unit;
    let compact_row_h = ws.compact_row_height();
    let narrow = ws.active_tab().is_some_and(|tab| {
        let pane = &tab.model.pane;
        pane.view_mode.for_location(&pane.location) == ViewMode::Columns
    });

    range
        .filter_map(|display_idx| {
            let model = &ws.active_tab()?.model.pane;
            let vis_idx = match *model.details_rows.get(display_idx)? {
                DetailsDisplayRow::GroupHeader { label, count } => {
                    return Some(render_group_header(ws, label, count, compact_row_h));
                }
                DetailsDisplayRow::Entry(vis_idx) => vis_idx,
            };
            let entry = model.visible_entry(vis_idx)?.clone();
            let selected = model.selection.contains(vis_idx);
            let is_cursor = model.selection.cursor == Some(vis_idx);
            let sys_icon = ws.get_or_request_entry_icon(&entry, 32);
            let size: SharedString = format_entry_size(&entry, unit).unwrap_or_default().into();
            let drop_dir = entry
                .location
                .as_local_path()
                .filter(|_| entry.is_dir())
                .map(|path| path.to_path_buf());

            let row = h_flex()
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
                .hover(move |s| if selected { s } else { s.bg(p.hover_bg()) })
                .map(|el| entry_drag_source(el, ws, &entry, p))
                .when_some(drop_dir, |el, dir| {
                    folder_drop_target(
                        el,
                        dir,
                        move |style| style.bg(soft_tint(p.accent_primary, 0.22)),
                        cx,
                    )
                })
                .map(|el| entry_click_handlers(el, vis_idx, cx))
                .child(render_compact_entry_name(ws, &entry, sys_icon))
                .when(!narrow, |el| {
                    el.child(
                        div()
                            .text_size(ws.ui_px(13.))
                            .text_color(solid(p.text_muted))
                            .child(size),
                    )
                });

            Some(
                div()
                    .w_full()
                    .h(px(compact_row_h))
                    .pl(px(6.))
                    .pr(px(if narrow { 6. } else { LIST_MARQUEE_GUTTER_PX }))
                    .bg(p.row_outer_bg())
                    .child(row)
                    .into_any_element(),
            )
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
