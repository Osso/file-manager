//! Home overview cards and quick access.

use super::*;

/// Renders the "Home / This PC" overview dashboard with Quick Access cards and Drive cards.
pub fn render_home_view(
    ws: &Workspace,
    side: PaneSide,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let unit = ws.settings.size_unit;
    let split_enabled = ws.active_tab().is_some_and(|t| t.model.split_enabled);
    const HOME_HORIZONTAL_PADDING_PX: f32 = 48.0;
    const MIN_HOME_CONTENT_WIDTH_PX: f32 = 220.0;
    const QUICK_ACCESS_CARD_WIDTH_PX: f32 = 230.0;
    const QUICK_ACCESS_GAP_PX: f32 = 10.0;
    const DRIVE_CARD_WIDTH_PX: f32 = 280.0;
    const DRIVE_GAP_PX: f32 = 14.0;
    let inner_w = (ws.estimated_pane_width(split_enabled) - HOME_HORIZONTAL_PADDING_PX)
        .max(MIN_HOME_CONTENT_WIDTH_PX);
    let visible_quick_access: Vec<_> = ws
        .settings
        .ordered_quick_access(&ws.known_folders)
        .into_iter()
        .filter(|f| ws.settings.is_quick_access_visible(f.kind))
        .collect();
    let qa_cols = (((inner_w + QUICK_ACCESS_GAP_PX) / QUICK_ACCESS_CARD_WIDTH_PX)
        .floor()
        .clamp(1.0, 5.0) as u16)
        .min(visible_quick_access.len().max(1) as u16)
        .max(1);
    let drv_cols = (((inner_w + DRIVE_GAP_PX) / DRIVE_CARD_WIDTH_PX)
        .floor()
        .clamp(1.0, 4.0) as u16)
        .min(ws.volumes.len().max(1) as u16)
        .max(1);

    v_flex()
        .id(match side {
            PaneSide::Left => "home-view-left",
            PaneSide::Right => "home-view-right",
        })
        .size_full()
        .bg(p.canvas_bg())
        .overflow_y_scrollbar()
        .p_5()
        .gap_6()
        .when(!visible_quick_access.is_empty(), |el| {
            el.child(render_quick_access(
                visible_quick_access,
                qa_cols,
                side,
                p,
                cx,
            ))
        })
        .child(render_drives(ws, drv_cols, side, unit, p, cx))
        .child(render_tools(ws, qa_cols, side, unit, p, cx))
}

fn home_section_header(title: &'static str, p: Palette) -> impl IntoElement {
    div()
        .text_xs()
        .font_semibold()
        .text_color(solid(p.text_secondary))
        .child(title)
}

fn render_quick_access(
    visible_quick_access: Vec<file_manager_core::KnownFolder>,
    qa_cols: u16,
    side: PaneSide,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    v_flex()
        .gap_2p5()
        .child(home_section_header("Quick Access", p))
        .child(
            div().w_full().grid().grid_cols(qa_cols).gap_2().children(
                visible_quick_access
                    .into_iter()
                    .enumerate()
                    .map(|(i, folder)| {
                        let target = Location::local(&folder.path);
                        let mid_target = target.clone();
                        let folder_ctx = folder.clone();
                        let icon = known_folder_icon(folder.kind);
                        let name: SharedString = folder.name.clone().into();
                        let sub: SharedString = folder.path.to_string_lossy().into_owned().into();

                        h_flex()
                            .id((
                                match side {
                                    PaneSide::Left => "home-qa-l",
                                    PaneSide::Right => "home-qa-r",
                                },
                                i,
                            ))
                            .w_full()
                            .min_w_0()
                            .p_2p5()
                            .gap_2p5()
                            .items_center()
                            .rounded(px(RADIUS_ROW))
                            .cursor_pointer()
                            .bg(p.card_bg())
                            .border_1()
                            .border_color(p.border_cut())
                            .hover(move |s| s.bg(p.card_hover_bg()).border_color(solid(p.border)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    this.navigate_pane(side, target.clone(), window, cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Middle,
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    if this.settings.show_tabs {
                                        this.open_new_tab(mid_target.clone(), window, cx);
                                    } else {
                                        this.navigate_pane(side, mid_target.clone(), window, cx);
                                    }
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    this.open_context_menu(
                                        ev.position,
                                        ContextMenuTarget::KnownFolder(folder_ctx.clone()),
                                        cx,
                                    );
                                }),
                            )
                            .child(
                                div()
                                    .w(px(32.))
                                    .h(px(32.))
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(RADIUS_CONTROL))
                                    .bg(soft_tint(p.accent_primary, 0.12))
                                    .child(
                                        Icon::new(icon).small().text_color(solid(p.accent_primary)),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(solid(p.text_primary))
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(13.))
                                            .text_color(solid(p.text_muted))
                                            .child(sub),
                                    ),
                            )
                    }),
            ),
        )
}

fn render_drives(
    ws: &Workspace,
    drv_cols: u16,
    side: PaneSide,
    unit: file_manager_core::SizeUnit,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    v_flex()
        .gap_2p5()
        .child(home_section_header("Devices and Drives", p))
        .child(div().w_full().grid().grid_cols(drv_cols).gap_3().children(
            ws.volumes.iter().enumerate().map(|(i, vol)| {
                let target = Location::local(&vol.root_path);
                let mid_target = target.clone();
                let vol_ctx = vol.clone();
                let frac = vol.used_fraction();
                let bar_hex = usage_bar_color(frac, p);
                let title: SharedString = vol.display_name().into();
                let fs_label: SharedString = vol.file_system.clone().into();
                let pct_label: SharedString = format!("{:.0}%", frac * 100.0).into();
                let space_label: SharedString = format!(
                    "{} free of {}",
                    format_size(vol.free_bytes, unit),
                    format_size(vol.total_bytes, unit)
                )
                .into();

                v_flex()
                    .id((
                        match side {
                            PaneSide::Left => "home-drv-l",
                            PaneSide::Right => "home-drv-r",
                        },
                        i,
                    ))
                    .w_full()
                    .min_w_0()
                    .p_3()
                    .gap_2()
                    .rounded(px(RADIUS_ROW))
                    .cursor_pointer()
                    .bg(p.card_bg())
                    .border_1()
                    .border_color(p.border_cut())
                    .hover(move |s| s.bg(p.card_hover_bg()).border_color(solid(p.border)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            this.navigate_pane(side, target.clone(), window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            if this.settings.show_tabs {
                                this.open_new_tab(mid_target.clone(), window, cx);
                            } else {
                                this.navigate_pane(side, mid_target.clone(), window, cx);
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            this.open_context_menu(
                                ev.position,
                                ContextMenuTarget::Volume(vol_ctx.clone()),
                                cx,
                            );
                        }),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(drive_kind_icon(vol.kind))
                                            .small()
                                            .text_color(solid(p.accent_primary)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(solid(p.text_primary))
                                            .child(title),
                                    ),
                            )
                            .when(!vol.file_system.is_empty(), |el| {
                                el.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(3.))
                                        .bg(solid(p.bg_base))
                                        .border_1()
                                        .border_color(solid(p.border_subtle))
                                        .text_size(px(12.))
                                        .text_color(solid(p.text_secondary))
                                        .child(fs_label),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded(px(3.))
                            .bg(solid(p.border_subtle))
                            .overflow_hidden()
                            .child(div().h_full().w(relative(frac)).bg(solid(bar_hex))),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(solid(p.text_muted))
                                    .child(space_label),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_medium()
                                    .text_color(solid(p.text_secondary))
                                    .child(pct_label),
                            ),
                    )
            }),
        ))
}

fn render_tools(
    ws: &Workspace,
    qa_cols: u16,
    side: PaneSide,
    unit: file_manager_core::SizeUnit,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    v_flex()
        .gap_2p5()
        .child(home_section_header("Tools", p))
        .child(
            div()
                .w_full()
                .grid()
                .grid_cols(qa_cols.clamp(1, 3))
                .gap_2()
                .child({
                    let da = &ws.disk_analyzer;
                    let subtitle: SharedString = if da.scanning {
                        "Scanning disk usage...".into()
                    } else if let Some(ref tree) = da.tree
                        && let Some(ref target) = da.target
                    {
                        let sz = tree.get(tree.root).map(|r| r.logical_size).unwrap_or(0);
                        format!("{} • {}", target.label(), format_size(sz, unit)).into()
                    } else {
                        "Visualize folder sizes, Treemap, largest files & extensions".into()
                    };
                    h_flex()
                        .id(match side {
                            PaneSide::Left => "home-tool-disk-l",
                            PaneSide::Right => "home-tool-disk-r",
                        })
                        .w_full()
                        .min_w_0()
                        .p_2p5()
                        .gap_2p5()
                        .items_center()
                        .rounded(px(RADIUS_ROW))
                        .cursor_pointer()
                        .bg(p.card_bg())
                        .border_1()
                        .border_color(p.border_cut())
                        .hover(move |s| s.bg(p.card_hover_bg()).border_color(solid(p.border)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseDownEvent, window, cx| {
                                this.open_disk_analyzer(None, false, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .w(px(32.))
                                .h(px(32.))
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .justify_center()
                                .rounded(px(RADIUS_CONTROL))
                                .bg(soft_tint(p.accent_primary, 0.12))
                                .child(
                                    Icon::new(LucideIcon::HardDrive)
                                        .small()
                                        .text_color(solid(p.accent_primary)),
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(solid(p.text_primary))
                                        .child("Disk Space Analyzer"),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(13.))
                                        .text_color(solid(p.text_muted))
                                        .child(subtitle),
                                ),
                        )
                }),
        )
}
