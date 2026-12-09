use file_manager_core::{GroupBy, Location, PaneSide, ViewMode};
use gpui_kit::{
    AnyElement, Context, MouseButton, MouseDownEvent, NavigationDirection, Pixels, Point,
    ScrollEvent, SharedString,
    assets::IconName as LucideIcon,
    component::{
        Disableable as _, Icon, Sizable as _, Size, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        v_flex,
    },
    div,
    prelude::*,
    px,
};

use crate::theme::{
    Palette, RADIUS_CONTROL, RADIUS_ROW, format_size, full_hit_input, path_tooltip, soft_tint,
    solid,
};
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
                model.location.display_path(),
                is_active,
                ws.ui_px(26.),
                p,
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
                    .px_3()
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
                                .px_1p5()
                                .rounded(px(3.))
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
fn render_split_pane_header(
    path: String,
    is_active: bool,
    height: Pixels,
    p: Palette,
) -> impl IntoElement {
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
                .h(height)
                .px_3()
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
    let bar_h = ws.ui_px(ADDRESS_BAR_HEIGHT);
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
            .h(bar_h)
            .px_2p5()
            .items_center()
            .rounded(px(RADIUS_ROW))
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
            .h(bar_h)
            .px_1p5()
            .items_center()
            .overflow_hidden()
            .rounded(px(RADIUS_ROW))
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
                    .gap_0p5()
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
                            .gap_0p5()
                            .when(i > 0, |el| {
                                el.child(
                                    Icon::new(LucideIcon::ChevronRight)
                                        .small()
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
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(px(RADIUS_CONTROL))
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

    v_flex()
        .w_full()
        .flex_shrink_0()
        .child(
            h_flex()
                .w_full()
                .h(ws.ui_px(ADDRESS_BAR_HEIGHT + 12.))
                .px_2()
                .gap_1p5()
                .flex_shrink_0()
                .items_center()
                .bg(p.chrome_bg())
                .border_b_1()
                .border_color(p.border_cut())
                // History & Up navigation buttons
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_0p5()
                        .child(
                            Button::new((side_tag, 1usize))
                                .with_size(Size::XSmall)
                                .ghost()
                                .disabled(!can_back)
                                .icon(LucideIcon::ArrowLeft)
                                .tooltip("Back (Alt+Left)")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.go_back(side, window, cx);
                                })),
                        )
                        .child(
                            Button::new((side_tag, 2usize))
                                .with_size(Size::XSmall)
                                .ghost()
                                .disabled(!can_forward)
                                .icon(LucideIcon::ArrowRight)
                                .tooltip("Forward (Alt+Right)")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.go_forward(side, window, cx);
                                })),
                        )
                        .child(
                            Button::new((side_tag, 3usize))
                                .with_size(Size::XSmall)
                                .ghost()
                                .disabled(!can_up)
                                .icon(LucideIcon::ArrowUp)
                                .tooltip("Up (Alt+Up)")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.go_up(side, window, cx);
                                })),
                        )
                        .child(
                            Button::new((side_tag, 4usize))
                                .with_size(Size::XSmall)
                                .ghost()
                                .icon(LucideIcon::RefreshCw)
                                .tooltip("Refresh (F5)")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.refresh_pane(side, window, cx);
                                })),
                        ),
                )
                // Breadcrumbs / Editable Address Input
                .child(address_bar)
                // Inline quick filter input (borderless inside single outer container)
                // Hidden until `/` (always shown in the Open/Save picker) so the path bar
                // keeps its width in narrow and split panes.
                .when(
                    !is_special_view
                        && (pane_ui.filter_open || filter_non_empty || ws.file_picker.is_some()),
                    |el| {
                        el.child(
                            h_flex()
                                .w(ws.ui_px(186.))
                                .h(bar_h)
                                .px_2()
                                .gap_1()
                                .flex_shrink_0()
                                .items_center()
                                .rounded(px(RADIUS_ROW))
                                .bg(p.input_bg())
                                .border_1()
                                .border_color(if filter_non_empty {
                                    solid(p.accent_primary)
                                } else {
                                    p.border_cut()
                                })
                                .child(
                                    Icon::new(LucideIcon::Search)
                                        .xsmall()
                                        .text_color(solid(p.text_muted)),
                                )
                                .child(
                                    full_hit_input(
                                        (side_tag, 103usize),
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
                                            .id((side_tag, 104usize))
                                            .w(px(16.))
                                            .h(px(16.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(3.))
                                            .cursor_pointer()
                                            .text_color(solid(p.text_muted))
                                            .hover(move |s| {
                                                s.bg(solid(p.bg_hover))
                                                    .text_color(solid(p.text_primary))
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, window, cx| {
                                                    this.clear_pane_filter(side, window, cx);
                                                }),
                                            )
                                            .child(Icon::new(LucideIcon::X).xsmall()),
                                    )
                                }),
                        )
                    },
                )
                // View mode segmented buttons & Hidden files toggle
                .when(!is_special_view, |el| {
                    el.child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_0p5()
                            .p_0p5()
                            .rounded(px(RADIUS_CONTROL))
                            .bg(p.input_bg())
                            .border_1()
                            .border_color(p.border_cut())
                            .when(matches!(model.location, Location::Local(_)), |el| {
                                el.child(view_mode_btn(
                                    side,
                                    ViewMode::Columns,
                                    view_mode == ViewMode::Columns,
                                    LucideIcon::Columns2,
                                    ws.ui_px(24.),
                                    p,
                                    cx,
                                ))
                            })
                            .child(view_mode_btn(
                                side,
                                ViewMode::Details,
                                view_mode == ViewMode::Details,
                                LucideIcon::LayoutList,
                                ws.ui_px(24.),
                                p,
                                cx,
                            ))
                            .child(view_mode_btn(
                                side,
                                ViewMode::Grid,
                                view_mode == ViewMode::Grid,
                                LucideIcon::LayoutGrid,
                                ws.ui_px(24.),
                                p,
                                cx,
                            ))
                            .child(view_mode_btn(
                                side,
                                ViewMode::Compact,
                                view_mode == ViewMode::Compact,
                                LucideIcon::List,
                                ws.ui_px(24.),
                                p,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .id((side_tag, 106usize))
                            .h(ws.ui_px(26.))
                            .px_2()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_CONTROL))
                            .cursor_pointer()
                            .bg(if group_by != GroupBy::None {
                                soft_tint(p.accent_primary, 0.14)
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .border_1()
                            .border_color(if group_by != GroupBy::None {
                                solid(p.accent_primary)
                            } else {
                                p.border_cut()
                            })
                            .text_xs()
                            .font_medium()
                            .text_color(if group_by != GroupBy::None {
                                solid(p.accent_primary)
                            } else {
                                solid(p.text_secondary)
                            })
                            .hover(move |s| {
                                s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary))
                            })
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
                        div()
                            .id((side_tag, 105usize))
                            .w(ws.ui_px(26.))
                            .h(ws.ui_px(26.))
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_CONTROL))
                            .cursor_pointer()
                            .bg(if show_hidden {
                                soft_tint(p.accent_primary, 0.14)
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .text_color(if show_hidden {
                                solid(p.accent_primary)
                            } else {
                                solid(p.text_muted)
                            })
                            .hover(move |s| {
                                s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_hidden_for_pane(side, cx);
                            }))
                            .child(
                                Icon::new(if show_hidden {
                                    LucideIcon::Eye
                                } else {
                                    LucideIcon::EyeOff
                                })
                                .xsmall(),
                            ),
                    )
                }),
        )
        // Candidates of an ambiguous Tab completion in the address bar
        .when(
            editing_address && !pane_ui.address_candidates.is_empty(),
            |el| el.child(render_address_candidates(&pane_ui.address_candidates, p)),
        )
        .into_any_element()
}

fn view_mode_btn(
    side: PaneSide,
    mode: ViewMode,
    active: bool,
    icon: LucideIcon,
    size: Pixels,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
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

    div()
        .id(id)
        .w(size)
        .h(size - px(2.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .cursor_pointer()
        .bg(if active {
            soft_tint(p.accent_primary, 0.16)
        } else {
            gpui_kit::transparent_black()
        })
        .text_color(if active {
            solid(p.accent_primary)
        } else {
            solid(p.text_muted)
        })
        .hover(move |s| {
            if active {
                s
            } else {
                s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary))
            }
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_pane_view_mode(side, mode, cx);
        }))
        .child(Icon::new(icon).xsmall())
}

/// Height of the address bar and the filter box; the navigation strip adds 12 px.
const ADDRESS_BAR_HEIGHT: f32 = 36.;

/// Shell-style candidate list shown after Tab when several directories match.
fn render_address_candidates(candidates: &[String], p: Palette) -> impl IntoElement + use<> {
    h_flex()
        .w_full()
        .flex_wrap()
        .flex_shrink_0()
        .px_3()
        .py_1p5()
        .gap_x_4()
        .gap_y_1()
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
