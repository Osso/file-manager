use file_manager_core::{GroupBy, Location, PaneSide, ViewMode};
use gpui_kit::{
    AnyElement, Context, Div, ElementId, MouseButton, MouseDownEvent, NavigationDirection, Point,
    ScrollEvent, SharedString, Stateful, Window,
    assets::IconName as LucideIcon,
    component::{
        Icon, Sizable as _, Size, StyledExt as _, h_flex, input::Input, tooltip::Tooltip, v_flex,
    },
    div,
    prelude::*,
    px,
};

use crate::theme::{Palette, format_size, full_hit_input, path_tooltip, soft_tint, solid};
use crate::ui::disk_analyzer::render_disk_analyzer;
use crate::ui::views::{
    render_compact_view, render_details_view, render_grid_view, render_home_view, render_trash_view,
};
use crate::ui::workspace::{
    AcceptAddressSuggestion, CompleteAddress, Workspace, columns::render_columns_view,
};

/// Renders one explorer pane: the active view and its status footer. In split view a slim
/// header shows the pane's path; the navigation toolbar is drawn by [`render_pane_toolbar`].
pub fn render_pane(
    ws: &Workspace,
    side: PaneSide,
    is_split: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let Some(tab) = ws.active_tab() else {
        return v_flex().size_full().bg(p.canvas_bg()).into_any_element();
    };
    let model = tab.model.pane(side);
    let is_active = !is_split || tab.model.active_pane == side;
    let unit = ws.settings.size_unit;

    let view_mode = model.view_mode.for_location(&model.location);
    let is_home = model.location == Location::Home;
    let is_disk_analyzer = model.location == Location::DiskAnalyzer;
    let is_trash = model.location == Location::Trash;
    let is_special_view = is_special_location(&model.location);
    let total_visible = model.filtered_indices.len();
    let selected_count = model.selection.len();
    let selected_bytes = model.selected_bytes;
    let pane_error = model.error.clone();
    let is_loading = model.loading;
    let filter_non_empty = !model.quick_filter.trim().is_empty();

    let body = if is_home {
        render_home_view(ws, side, cx).into_any_element()
    } else if is_disk_analyzer {
        render_disk_analyzer(ws, side, cx).into_any_element()
    } else if is_trash {
        render_trash_view(ws, side, cx).into_any_element()
    } else {
        match view_mode {
            ViewMode::Columns => render_columns_view(ws, side, cx).into_any_element(),
            ViewMode::Details => render_details_view(ws, side, cx).into_any_element(),
            ViewMode::Grid => render_grid_view(ws, side, cx).into_any_element(),
            ViewMode::Compact => render_compact_view(ws, side, cx).into_any_element(),
        }
    };

    v_flex()
        .id(match side {
            PaneSide::Left => "pane-root-left",
            PaneSide::Right => "pane-root-right",
        })
        .size_full()
        .bg(p.pane_container_bg())
        .overflow_hidden()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                this.set_active_pane(side, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Back),
            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                if !this.is_modal_blocking() {
                    window.prevent_default();
                    this.set_active_pane(side, cx);
                    this.go_back(side, window, cx);
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Forward),
            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                if !this.is_modal_blocking() {
                    window.prevent_default();
                    this.set_active_pane(side, cx);
                    this.go_forward(side, window, cx);
                }
            }),
        )
        .when(is_split, |el| {
            el.child(render_split_pane_header(
                ws,
                model.location.display_path(),
                is_active,
            ))
        })
        // Main scrollable / virtualized body
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(body),
        )
        // Compact inline pane footer (only for directory views or error states)
        .when(!is_special_view || pane_error.is_some(), |el| {
            let summary: SharedString = if let Some(err) = pane_error {
                err.into()
            } else if is_loading {
                "Loading directory...".into()
            } else if selected_count > 0 {
                if selected_bytes > 0 {
                    format!(
                        "{total_visible} items  •  {selected_count} selected ({})",
                        format_size(selected_bytes, unit)
                    )
                    .into()
                } else {
                    format!("{total_visible} items  •  {selected_count} selected").into()
                }
            } else {
                format!("{total_visible} items").into()
            };

            let has_err = model.error.is_some();
            el.child(
                h_flex()
                    .w_full()
                    .h(ws.ui_px(28.))
                    .px(ws.ui_px(8.))
                    .gap(ws.ui_px(8.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .bg(p.chrome_bg())
                    .border_t_1()
                    .border_color(p.border_cut())
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(if has_err {
                                solid(p.status_error)
                            } else {
                                solid(p.text_muted)
                            })
                            .child(summary),
                    )
                    .when(filter_non_empty, |inner| {
                        inner.child(
                            div()
                                .px(ws.ui_px(4.))
                                .rounded(ws.radius())
                                .bg(solid(p.bg_elevated))
                                .border_1()
                                .border_color(solid(p.border))
                                .text_xs()
                                .text_color(solid(p.text_secondary))
                                .child("Filtered"),
                        )
                    }),
            )
        })
        .into_any_element()
}

/// Slim header of a split pane: its path, with an accent line on the active pane.
fn render_split_pane_header(ws: &Workspace, path: String, is_active: bool) -> impl IntoElement {
    let p = ws.palette();
    v_flex()
        .w_full()
        .flex_shrink_0()
        .child(div().w_full().h(px(2.)).bg(if is_active {
            solid(p.accent_primary)
        } else {
            solid(p.border_subtle)
        }))
        .child(
            div()
                .w_full()
                .h(ws.ui_px(28.))
                .px(ws.ui_px(8.))
                .flex()
                .items_center()
                .overflow_hidden()
                .bg(p.chrome_bg())
                .border_b_1()
                .border_color(p.border_cut())
                .text_xs()
                .text_color(if is_active {
                    solid(p.text_primary)
                } else {
                    solid(p.text_muted)
                })
                // Ellipsis at the start: the last folders identify the pane.
                .child(
                    div()
                        .w_full()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis_start()
                        .child(SharedString::from(path)),
                ),
        )
}

fn is_special_location(location: &Location) -> bool {
    matches!(
        location,
        Location::Home | Location::DiskAnalyzer | Location::Trash
    )
}

fn side_tag(side: PaneSide) -> &'static str {
    match side {
        PaneSide::Left => "left",
        PaneSide::Right => "right",
    }
}

/// Navigation toolbar of the active pane: history buttons, path bar, filter and view controls.
/// Drawn once, full width above the sidebar, so a long path gets the whole window width.
pub fn render_pane_toolbar(ws: &Workspace, cx: &mut Context<Workspace>) -> AnyElement {
    let p = ws.palette();
    let Some(tab) = ws.active_tab() else {
        return div().into_any_element();
    };
    let side = tab.model.active_pane;
    let pane_ui = tab.pane_ui(side);
    let model = tab.model.pane(side);
    let can_back = model.can_go_back();
    let can_forward = model.can_go_forward();
    let can_up = model.can_go_up();
    let view_mode = model.view_mode.for_location(&model.location);
    let group_by = model.group_by;
    let show_hidden = model.show_hidden;
    let is_special_view = is_special_location(&model.location);
    let filter_non_empty = !model.quick_filter.trim().is_empty();
    let editing_address = pane_ui.editing_address;
    let control_h = ws.ui_px(CONTROL_HEIGHT);
    let side_tag = side_tag(side);

    let full_path_str = model.location.display_path();
    {
        let mut last_path = pane_ui.crumb_last_path.borrow_mut();
        if *last_path != full_path_str {
            *last_path = full_path_str.clone();
            pane_ui.crumb_pin_end.set(true);
        }
    }
    if !editing_address && pane_ui.crumb_pin_end.get() {
        pane_ui.crumb_scroll.set_offset(Point {
            x: px(-1_000_000.0),
            y: px(0.0),
        });
    }
    let full_path: SharedString = full_path_str.into();

    let address_bar = if editing_address {
        let tooltip_path = full_path.clone();
        h_flex()
            .id((side_tag, 100usize))
            .key_context("AddressBar")
            .on_action(cx.listener(move |this, _: &CompleteAddress, window, cx| {
                this.complete_address(side, window, cx);
            }))
            .on_action(
                cx.listener(move |this, _: &AcceptAddressSuggestion, window, cx| {
                    this.accept_address_suggestion(side, window, cx);
                }),
            )
            .flex_1()
            .min_w(px(140.))
            .h(control_h)
            .px_2p5()
            .items_center()
            .rounded(ws.radius())
            .bg(p.input_bg())
            .border_1()
            .border_color(solid(p.accent_primary))
            .tooltip(move |window, cx| path_tooltip(tooltip_path.clone(), window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        full_hit_input(
                            (side_tag, 101usize),
                            &pane_ui.address_input,
                            Input::new(&pane_ui.address_input)
                                .with_size(Size::Small)
                                .appearance(false),
                        )
                        .size_full(),
                    )
                    .when_some(address_ghost(pane_ui, cx), |el, (typed, rest)| {
                        el.child(render_address_ghost(typed, rest, p))
                    }),
            )
            .into_any_element()
    } else {
        let crumbs = model.location.breadcrumbs();
        let last_idx = crumbs.len().saturating_sub(1);
        let tooltip_path = full_path;

        h_flex()
            .id((side_tag, 102usize))
            .flex_1()
            .min_w(px(140.))
            .h(control_h)
            .px(ws.ui_px(2.))
            .items_center()
            .overflow_hidden()
            .rounded(ws.radius())
            .bg(p.input_bg())
            .border_1()
            .border_color(solid(p.border))
            .cursor_text()
            .tooltip(move |window, cx| path_tooltip(tooltip_path.clone(), window, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    if !window.default_prevented() {
                        window.prevent_default();
                        this.begin_edit_address(side, window, cx);
                    }
                }),
            )
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, window, cx| {
                this.scroll_pane_breadcrumbs(side, ev, window, cx);
            }))
            // Horizontally scrollable breadcrumb viewport: starts pinned to the rightmost/current
            // folder on navigation (clamped to 0 when the path fits), and lets the user scroll
            // smoothly left/right with the mouse wheel while hovering the address bar.
            .child(
                h_flex()
                    .id((side_tag, 105usize))
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .track_scroll(&pane_ui.crumb_scroll)
                    .items_center()
                    .on_scroll(cx.listener(move |this, _: &ScrollEvent, _, cx| {
                        this.unpin_pane_breadcrumbs(side);
                        cx.stop_propagation();
                    }))
                    .children(crumbs.into_iter().enumerate().map(|(i, seg)| {
                        let is_last = i == last_idx;
                        let target = seg.target;
                        let label: SharedString = seg.label.into();

                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .when(i > 0, |el| {
                                el.child(
                                    chrome_icon(ws, LucideIcon::ChevronRight, 12.)
                                        .text_color(solid(p.text_muted)),
                                )
                            })
                            .child(
                                div()
                                    .id((
                                        match side {
                                            PaneSide::Left => "crumb-l",
                                            PaneSide::Right => "crumb-r",
                                        },
                                        i,
                                    ))
                                    .h(ws.ui_px(CONTROL_HEIGHT - 6.))
                                    .px(ws.ui_px(6.))
                                    .flex()
                                    .items_center()
                                    .rounded(ws.radius())
                                    .cursor_pointer()
                                    .text_sm()
                                    .when(is_last, |el| el.font_semibold())
                                    .when(!is_last, |el| el.font_medium())
                                    .text_color(if is_last {
                                        solid(p.text_primary)
                                    } else {
                                        solid(p.text_secondary)
                                    })
                                    .hover(move |s| {
                                        s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary))
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                            window.prevent_default();
                                            if is_last {
                                                this.begin_edit_address(side, window, cx);
                                            } else {
                                                this.navigate_pane(
                                                    side,
                                                    target.clone(),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        }),
                                    )
                                    .child(label),
                            )
                    })),
            )
            // Guaranteed empty right-side click area so the user can always click to edit and
            // select the entire path even when breadcrumbs overflow.
            .child(div().flex_1().min_w(px(36.)).h_full().flex_shrink_0())
            .into_any_element()
    };

    let show_filter =
        !is_special_view && (pane_ui.filter_open || filter_non_empty || ws.file_picker.is_some());

    v_flex()
        .w_full()
        .flex_shrink_0()
        .child(
            h_flex()
                .w_full()
                .h(ws.ui_px(CONTROL_HEIGHT + 12.))
                .px(ws.ui_px(8.))
                .gap(ws.ui_px(8.))
                .flex_shrink_0()
                .items_center()
                .bg(p.chrome_bg())
                .border_b_1()
                .border_color(p.border_cut())
                .child(render_history_buttons(
                    ws,
                    side,
                    [can_back, can_forward, can_up],
                    cx,
                ))
                .child(address_bar)
                // Hidden until `/` (always shown in the Open/Save picker) so the path bar
                // keeps its width in narrow and split panes.
                .when(show_filter, |el| {
                    el.child(render_filter_box(ws, side, filter_non_empty, cx))
                })
                .when(!is_special_view, |el| {
                    let local = matches!(model.location, Location::Local(_));
                    el.child(render_view_mode_group(ws, side, view_mode, local, cx))
                        .child(
                            toggle_control(ws, (side_tag, 106usize), group_by != GroupBy::None)
                                .px(ws.ui_px(8.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.cycle_pane_group_by(side, cx);
                                }))
                                .child(match group_by {
                                    GroupBy::None => "Group",
                                    GroupBy::Type => "Type",
                                    GroupBy::DateModified => "Date",
                                }),
                        )
                        .child(
                            toggle_control(ws, (side_tag, 107usize), show_hidden)
                                .w(control_h)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_hidden_for_pane(side, cx);
                                }))
                                .child(chrome_icon(
                                    ws,
                                    if show_hidden {
                                        LucideIcon::Eye
                                    } else {
                                        LucideIcon::EyeOff
                                    },
                                    ICON_SIZE,
                                )),
                        )
                }),
        )
        // Candidates of an ambiguous Tab completion in the address bar
        .when(
            editing_address && !pane_ui.address_candidates.is_empty(),
            |el| el.child(render_address_candidates(ws, &pane_ui.address_candidates)),
        )
        .into_any_element()
}

/// Back, forward, up and refresh buttons.
fn render_history_buttons(
    ws: &Workspace,
    side: PaneSide,
    enabled: [bool; 3],
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let tag = side_tag(side);
    let [can_back, can_forward, can_up] = enabled;
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(ws.ui_px(2.))
        .child(icon_button(
            ws,
            (tag, 1usize),
            LucideIcon::ArrowLeft,
            "Back (Alt+Left)",
            can_back,
            move |this, window, cx| this.go_back(side, window, cx),
            cx,
        ))
        .child(icon_button(
            ws,
            (tag, 2usize),
            LucideIcon::ArrowRight,
            "Forward (Alt+Right)",
            can_forward,
            move |this, window, cx| this.go_forward(side, window, cx),
            cx,
        ))
        .child(icon_button(
            ws,
            (tag, 3usize),
            LucideIcon::ArrowUp,
            "Up (Alt+Up)",
            can_up,
            move |this, window, cx| this.go_up(side, window, cx),
            cx,
        ))
        .child(icon_button(
            ws,
            (tag, 4usize),
            LucideIcon::RefreshCw,
            "Refresh (F5)",
            true,
            move |this, window, cx| this.refresh_pane(side, window, cx),
            cx,
        ))
}

/// Quick filter box: search icon, input and a clear button while it holds text.
fn render_filter_box(
    ws: &Workspace,
    side: PaneSide,
    filter_non_empty: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let tag = side_tag(side);
    let Some(tab) = ws.active_tab() else {
        return div().into_any_element();
    };
    let pane_ui = tab.pane_ui(side);
    h_flex()
        .w(ws.ui_px(186.))
        .h(ws.ui_px(CONTROL_HEIGHT))
        .px(ws.ui_px(8.))
        .gap(ws.ui_px(4.))
        .flex_shrink_0()
        .items_center()
        .rounded(ws.radius())
        .bg(p.input_bg())
        .border_1()
        .border_color(if filter_non_empty {
            solid(p.accent_primary)
        } else {
            p.border_cut()
        })
        .child(chrome_icon(ws, LucideIcon::Search, ICON_SIZE).text_color(solid(p.text_muted)))
        .child(
            full_hit_input(
                (tag, 103usize),
                &pane_ui.filter_input,
                Input::new(&pane_ui.filter_input)
                    .with_size(Size::XSmall)
                    .appearance(false),
            )
            .flex_1()
            .min_w_0(),
        )
        .when(filter_non_empty, |inner| {
            inner.child(
                div()
                    .id((tag, 104usize))
                    .size(ws.ui_px(CONTROL_HEIGHT - 16.))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(ws.radius())
                    .cursor_pointer()
                    .text_color(solid(p.text_muted))
                    .hover(move |s| s.bg(p.hover_bg()).text_color(solid(p.text_primary)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.clear_pane_filter(side, window, cx);
                        }),
                    )
                    .child(chrome_icon(ws, LucideIcon::X, 12.)),
            )
        })
        .into_any_element()
}

/// Outlined segmented group of the view mode buttons; Columns only for local folders.
fn render_view_mode_group(
    ws: &Workspace,
    side: PaneSide,
    current: ViewMode,
    local: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let modes = [
        (ViewMode::Columns, LucideIcon::Columns2),
        (ViewMode::Details, LucideIcon::LayoutList),
        (ViewMode::Grid, LucideIcon::LayoutGrid),
        (ViewMode::Compact, LucideIcon::List),
    ];
    h_flex()
        .flex_shrink_0()
        .h(ws.ui_px(CONTROL_HEIGHT))
        .p(ws.ui_px(2.))
        .gap(ws.ui_px(2.))
        .items_center()
        .rounded(ws.radius())
        .border_1()
        .border_color(p.border_cut())
        .children(
            modes
                .into_iter()
                .filter(|(mode, _)| local || *mode != ViewMode::Columns)
                .map(|(mode, icon)| {
                    view_mode_btn(ws, side, mode, mode == current, icon, cx).into_any_element()
                })
                .collect::<Vec<_>>(),
        )
}

fn view_mode_btn(
    ws: &Workspace,
    side: PaneSide,
    mode: ViewMode,
    active: bool,
    icon: LucideIcon,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let id = match (side, mode) {
        (PaneSide::Left, ViewMode::Columns) => "vm-l-columns",
        (PaneSide::Right, ViewMode::Columns) => "vm-r-columns",
        (PaneSide::Left, ViewMode::Details) => "vm-l-details",
        (PaneSide::Left, ViewMode::Grid) => "vm-l-grid",
        (PaneSide::Left, ViewMode::Compact) => "vm-l-compact",
        (PaneSide::Right, ViewMode::Details) => "vm-r-details",
        (PaneSide::Right, ViewMode::Grid) => "vm-r-grid",
        (PaneSide::Right, ViewMode::Compact) => "vm-r-compact",
    };
    // Fills the group's height inside its inset and border; square.
    let size = ws.ui_px(CONTROL_HEIGHT - 6.);

    div()
        .id(id)
        .size(size)
        .flex()
        .items_center()
        .justify_center()
        .rounded(ws.radius())
        .cursor_pointer()
        .map(|el| {
            if active {
                el.bg(soft_tint(p.accent_primary, 0.16))
                    .text_color(solid(p.accent_primary))
            } else {
                el.text_color(solid(p.text_secondary))
                    .hover(move |s| s.bg(p.hover_bg()).text_color(solid(p.text_primary)))
            }
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_pane_view_mode(side, mode, cx);
        }))
        .child(chrome_icon(ws, icon, ICON_SIZE))
}

/// Height of every toolbar and title bar control; the bars add 12 px.
pub(crate) const CONTROL_HEIGHT: f32 = 30.;
/// Size of the toolbar and title bar icons.
pub(crate) const ICON_SIZE: f32 = 16.;

pub(crate) fn chrome_icon(ws: &Workspace, icon: impl Into<Icon>, base: f32) -> Icon {
    Icon::new(icon).with_size(Size::Size(ws.ui_px(base)))
}

/// Square borderless icon button; a disabled one is dimmed and ignores clicks.
pub(crate) fn icon_button(
    ws: &Workspace,
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    tooltip: &'static str,
    enabled: bool,
    on_click: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let p = ws.palette();
    div()
        .id(id)
        .flex_shrink_0()
        .size(ws.ui_px(CONTROL_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .rounded(ws.radius())
        .text_color(solid(p.text_secondary))
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        .map(|el| {
            if !enabled {
                return el.opacity(0.4);
            }
            el.cursor_pointer()
                .hover(move |s| s.bg(p.hover_bg()).text_color(solid(p.text_primary)))
                .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
        })
        .child(chrome_icon(ws, icon, ICON_SIZE))
}

/// Outlined toggle, accent-tinted while `active`; the caller sets width, content and click.
fn toggle_control(ws: &Workspace, id: impl Into<ElementId>, active: bool) -> Stateful<Div> {
    let p = ws.palette();
    div()
        .id(id)
        .flex_shrink_0()
        .h(ws.ui_px(CONTROL_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .rounded(ws.radius())
        .cursor_pointer()
        .border_1()
        .text_xs()
        .font_medium()
        .map(|el| {
            if active {
                return el
                    .bg(soft_tint(p.accent_primary, 0.14))
                    .border_color(solid(p.accent_primary))
                    .text_color(solid(p.accent_primary));
            }
            el.border_color(p.border_cut())
                .text_color(solid(p.text_secondary))
                .hover(move |s| s.bg(p.hover_bg()).text_color(solid(p.text_primary)))
        })
}

/// Shell-style candidate list shown after Tab when several directories match.
fn render_address_candidates(ws: &Workspace, candidates: &[String]) -> impl IntoElement + use<> {
    let p = ws.palette();
    h_flex()
        .w_full()
        .flex_wrap()
        .flex_shrink_0()
        .px(ws.ui_px(8.))
        .py(ws.ui_px(4.))
        .gap_x(ws.ui_px(16.))
        .gap_y(ws.ui_px(2.))
        .bg(p.chrome_bg())
        .border_b_1()
        .border_color(p.border_cut())
        .children(candidates.iter().map(|name| {
            div()
                .text_sm()
                .text_color(solid(p.text_secondary))
                .child(SharedString::from(format!("{name}/")))
        }))
}

/// Typed text and inline suggestion, when the cursor sits at the end of the address.
fn address_ghost(
    pane_ui: &crate::ui::workspace::PaneUiState,
    cx: &Context<Workspace>,
) -> Option<(String, String)> {
    let rest = pane_ui.address_suggestion.clone()?;
    let input = pane_ui.address_input.read(cx);
    let typed = input.value().to_string();
    (input.cursor() == typed.len()).then_some((typed, rest))
}

/// Draws the suggestion after the typed text, aligned with the `Size::Small` input text
/// (8 px left padding, `text_sm`). The typed part is invisible and only reserves its width.
fn render_address_ghost(typed: String, rest: String, p: Palette) -> impl IntoElement {
    h_flex()
        .absolute()
        .inset_0()
        .pl(px(8.))
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_sm()
        .child(div().text_color(gpui_kit::transparent_black()).child(typed))
        .child(div().text_color(solid(p.text_muted)).child(rest))
}
