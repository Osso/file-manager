//! Appearance, theme, backdrop and icon options.

use super::*;

/// Drag token for smooth pointer-captured dragging of the Surface Opacity slider
/// (uses GPUI's `DispatchPhase::Capture` `on_drag_move`, immune to modal `.occlude()`).
#[derive(Clone)]
struct DragBackdropOpacity;

/// Invisible drag ghost so dragging the slider moves only the thumb smoothly.
struct EmptySliderDragView;

impl Render for EmptySliderDragView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub(super) fn render_appearance_section(
    ws: &Workspace,
    p: Palette,
    is_windows: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let theme_subtitle: SharedString = if ws.settings.theme == ThemePreset::FilesSystem {
        let mode_label = if ws.system_is_dark { "Dark" } else { "Light" };
        format!("Follows OS system mode using the Files palette (currently {mode_label}).").into()
    } else {
        "Files palettes appear first, followed by Obsidian Dark.".into()
    };

    let config_path_display: SharedString = file_manager_core::AppSettings::config_path()
        .to_string_lossy()
        .into_owned()
        .into();
    let custom_color_count = ws.effective_colors.active_count();
    let config_status_note: SharedString = if let Some(ref err) = ws.config_error {
        format!("Config warning: {err}").into()
    } else if let Some(ref name) = ws.active_theme_name {
        format!(
            "Live-reloaded TOML · Active theme file: {name} ({custom_color_count} color overrides)"
        )
        .into()
    } else if custom_color_count > 0 {
        format!("Live-reloaded TOML · {custom_color_count} custom [colors] override(s) active")
            .into()
    } else {
        format!("Live-reloaded TOML · {config_path_display}").into()
    };

    v_flex()
        .gap_2()
        .child(section_heading("APPEARANCE", p))
        .child(
            v_flex()
                .rounded(px(RADIUS_ROW))
                .bg(solid(p.bg_base))
                .border_1()
                .border_color(solid(p.border_subtle))
                .overflow_hidden()
                // Live-reloaded config.toml bar (custom colors, theme_file, fonts, scripts)
                .child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(setting_label_shared(
                            "Configuration File (config.toml)",
                            config_status_note,
                            p,
                        ))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_1p5()
                                .child(
                                    Button::new("settings-open-config-toml")
                                        .with_size(Size::XSmall)
                                        .primary()
                                        .label("Open config.toml")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_config_file(cx);
                                        })),
                                )
                                .child(
                                    Button::new("settings-reload-config-toml")
                                        .with_size(Size::XSmall)
                                        .ghost()
                                        .label("Reload")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.request_config_reload(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("settings-open-config-dir")
                                        .with_size(Size::XSmall)
                                        .ghost()
                                        .label("Open Config Folder")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_config_folder(window, cx);
                                        })),
                                )
                                .when(
                                    ws.active_theme_name.is_some() || custom_color_count > 0,
                                    |el| {
                                        el.child(
                                            Button::new("settings-clear-custom-colors")
                                                .with_size(Size::XSmall)
                                                .ghost()
                                                .label("Reset Custom Colors")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.clear_custom_color_overrides(window, cx);
                                                })),
                                        )
                                    },
                                ),
                        ),
                )
                // UI Scale & Grid Tile Size (configurable here and in config.toml)
                .child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(setting_label(
                            "UI Scale",
                            "Scales typography and spacing across all windows (also ui_scale_pct in config.toml).",
                            p,
                        ))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_1p5()
                                .children(
                                    [
                                        (85u16, "85%"),
                                        (90, "90%"),
                                        (100, "100%"),
                                        (110, "110%"),
                                        (125, "125%"),
                                        (140, "140%"),
                                    ]
                                    .into_iter()
                                    .map(|(pct, label)| {
                                        let id: SharedString = format!("ui-scale-{pct}").into();
                                        choice_pill(
                                            id,
                                            label,
                                            ws.settings.ui_scale_pct == pct,
                                            p,
                                            cx.listener(move |this, _, window, cx| {
                                                this.set_ui_scale_pct(pct, window, cx);
                                            }),
                                        )
                                    }),
                                )
                                .when(
                                    !matches!(
                                        ws.settings.ui_scale_pct,
                                        85 | 90 | 100 | 110 | 125 | 140
                                    ),
                                    |el| {
                                        let custom_lbl: SharedString =
                                            format!("Custom ({}%)", ws.settings.ui_scale_pct)
                                                .into();
                                        el.child(
                                            div()
                                                .px_2p5()
                                                .py_1()
                                                .rounded(px(RADIUS_CONTROL))
                                                .bg(soft_tint(p.accent_primary, 0.14))
                                                .border_1()
                                                .border_color(solid(p.accent_primary))
                                                .text_xs()
                                                .font_medium()
                                                .text_color(solid(p.accent_primary))
                                                .child(custom_lbl),
                                        )
                                    },
                                ),
                        ),
                )
                .child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(setting_label(
                            "Grid Tile Size",
                            "Controls card, icon, and thumbnail size in Grid view (grid_item_size in config.toml).",
                            p,
                        ))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_1p5()
                                .children(
                                    [
                                        (92u16, "Small (92px)"),
                                        (116, "Default (116px)"),
                                        (144, "Large (144px)"),
                                        (168, "XL (168px)"),
                                    ]
                                    .into_iter()
                                    .map(|(px_size, label)| {
                                        let id: SharedString =
                                            format!("grid-size-{px_size}").into();
                                        choice_pill(
                                            id,
                                            label,
                                            ws.settings.grid_item_size == px_size,
                                            p,
                                            cx.listener(move |this, _, _, cx| {
                                                this.set_grid_item_size(px_size, cx);
                                            }),
                                        )
                                    }),
                                )
                                .when(
                                    !matches!(ws.settings.grid_item_size, 92 | 116 | 144 | 168),
                                    |el| {
                                        let custom_lbl: SharedString =
                                            format!("Custom ({}px)", ws.settings.grid_item_size)
                                                .into();
                                        el.child(
                                            div()
                                                .px_2p5()
                                                .py_1()
                                                .rounded(px(RADIUS_CONTROL))
                                                .bg(soft_tint(p.accent_primary, 0.14))
                                                .border_1()
                                                .border_color(solid(p.accent_primary))
                                                .text_xs()
                                                .font_medium()
                                                .text_color(solid(p.accent_primary))
                                                .child(custom_lbl),
                                        )
                                    },
                                ),
                        ),
                )
                // Theme Palette selector (Files System / Files Dark / Files Light / Obsidian)
                .child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(setting_label_shared("Theme Palette", theme_subtitle, p))
                        .child(h_flex().flex_wrap().gap_1p5().children(
                            ThemePreset::ALL.into_iter().map(|preset| {
                                let active = ws.settings.theme == preset;
                                let (swatch_bg, swatch_border) = match preset {
                                    ThemePreset::FilesSystem => (
                                        if ws.system_is_dark { 0x111111 } else { 0xfafafa },
                                        p.accent_primary,
                                    ),
                                    ThemePreset::FilesDark => (0x111111, 0x50c0ff),
                                    ThemePreset::FilesLight => (0xfafafa, 0x0070cb),
                                    ThemePreset::ObsidianDark => (0x09090b, 0x34d399),
                                };

                                div()
                                    .id(preset.label())
                                    .px_2p5()
                                    .py_1()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .rounded(px(RADIUS_CONTROL))
                                    .cursor_pointer()
                                    .bg(if active {
                                        soft_tint(p.accent_primary, 0.14)
                                    } else {
                                        solid(p.bg_surface)
                                    })
                                    .border_1()
                                    .border_color(if active {
                                        solid(p.accent_primary)
                                    } else {
                                        solid(p.border_subtle)
                                    })
                                    .hover(move |s| {
                                        if active {
                                            s
                                        } else {
                                            s.bg(solid(p.bg_hover))
                                        }
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.set_theme(preset, window, cx);
                                    }))
                                    .child(
                                        div()
                                            .w(px(10.))
                                            .h(px(10.))
                                            .rounded(px(999.))
                                            .bg(solid(swatch_bg))
                                            .border_1()
                                            .border_color(solid(swatch_border)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(if active {
                                                solid(p.accent_primary)
                                            } else {
                                                solid(p.text_primary)
                                            })
                                            .child(preset.short_label()),
                                    )
                            }),
                        )),
                )
                // Accent selector (Files colors first, then Obsidian colors)
                .child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(setting_label(
                            "Accent Color",
                            "Files accents appear first, followed by Obsidian accents.",
                            p,
                        ))
                        .child(h_flex().flex_wrap().gap_1p5().children(
                            AccentPreset::ALL.into_iter().map(|preset| {
                                let active = ws.settings.accent == preset;
                                let dot_hex = preset.primary_hex_for(p.is_dark);

                                div()
                                    .id(preset.label())
                                    .px_2()
                                    .py_1()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .rounded(px(RADIUS_CONTROL))
                                    .cursor_pointer()
                                    .bg(if active {
                                        soft_tint(dot_hex, 0.14)
                                    } else {
                                        solid(p.bg_surface)
                                    })
                                    .border_1()
                                    .border_color(if active {
                                        solid(dot_hex)
                                    } else {
                                        solid(p.border_subtle)
                                    })
                                    .hover(move |s| {
                                        if active {
                                            s
                                        } else {
                                            s.bg(solid(p.bg_hover))
                                        }
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_accent(preset, cx);
                                    }))
                                    .child(
                                        div()
                                            .w(px(10.))
                                            .h(px(10.))
                                            .rounded(px(999.))
                                            .bg(solid(dot_hex)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(solid(p.text_primary))
                                            .child(preset.short_label()),
                                    )
                            }),
                        )),
                )
                // Window Backdrop (Acrylic / Mica / Transparency — Windows DWM only)
                .when(is_windows, |el| el.child({
                    let current_backdrop = ws.settings.window_backdrop;
                    let current_opacity = WindowBackdrop::clamp_opacity(ws.settings.backdrop_opacity);
                    let backdrop_note: SharedString = if matches!(
                        current_backdrop,
                        WindowBackdrop::Mica | WindowBackdrop::MicaAlt
                    ) && !supports_native_mica()
                    {
                        "Windows 10 detected: using Acrylic blur fallback for Mica.".into()
                    } else {
                        current_backdrop.description().into()
                    };

                    v_flex()
                        .p_3()
                        .gap_2p5()
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(setting_label_shared(
                            "Window Backdrop (Acrylic & Transparency)",
                            backdrop_note,
                            p,
                        ))
                        .child(h_flex().flex_wrap().gap_1p5().children(
                            WindowBackdrop::ALL.into_iter().map(|mode| {
                                let id: &'static str = match mode {
                                    WindowBackdrop::None => "backdrop-none",
                                    WindowBackdrop::Acrylic => "backdrop-acrylic",
                                    WindowBackdrop::Mica => "backdrop-mica",
                                    WindowBackdrop::MicaAlt => "backdrop-mica-alt",
                                    WindowBackdrop::Transparent => "backdrop-transparent",
                                };
                                choice_pill(
                                    id,
                                    mode.label(),
                                    current_backdrop == mode,
                                    p,
                                    cx.listener(move |this, _, window, cx| {
                                        this.set_window_backdrop(mode, window, cx);
                                    }),
                                )
                            }),
                        ))
                        .when(current_backdrop.is_translucent(), |el| {
                            let min_op = f32::from(WindowBackdrop::MIN_OPACITY);
                            let max_op = f32::from(WindowBackdrop::MAX_OPACITY);
                            let progress = ((f32::from(current_opacity) - min_op)
                                / (max_op - min_op).max(1.0))
                            .clamp(0.0, 1.0);
                            let opacity_label: SharedString = format!("{current_opacity}%").into();
                            let slider_bounds = ws.backdrop_slider_bounds.clone();

                            el.child(
                                h_flex()
                                    .pt_1()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(setting_label(
                                        "Surface Opacity",
                                        "Drag or scroll to tune glass clarity vs. text contrast.",
                                        p,
                                    ))
                                    .child(
                                        h_flex()
                                            .id("backdrop-opacity-slider-wrap")
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap_2p5()
                                            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                                                cx.stop_propagation();
                                                let dy = match ev.delta {
                                                    ScrollDelta::Lines(pt) => pt.y,
                                                    ScrollDelta::Pixels(pt) => {
                                                        f32::from(pt.y) / 20.0
                                                    }
                                                };
                                                if dy.abs() > 0.001 {
                                                    let step = if dy > 0.0 { 2 } else { -2 };
                                                    this.nudge_backdrop_opacity(step, cx);
                                                }
                                            }))
                                            .child(
                                                div()
                                                    .id("backdrop-opacity-slider")
                                                    .w(px(164.))
                                                    .h(px(24.))
                                                    .relative()
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(
                                                            |this,
                                                             ev: &MouseDownEvent,
                                                             _,
                                                             cx| {
                                                                this.set_backdrop_opacity_from_position(
                                                                    ev.position.x,
                                                                    true,
                                                                    cx,
                                                                );
                                                            },
                                                        ),
                                                    )
                                                    .on_drag(
                                                        DragBackdropOpacity,
                                                        |_, _, _, cx| {
                                                            cx.stop_propagation();
                                                            cx.new(|_| EmptySliderDragView)
                                                        },
                                                    )
                                                    .on_drag_move::<DragBackdropOpacity>(
                                                        cx.listener(
                                                            |this,
                                                             ev: &DragMoveEvent<DragBackdropOpacity>,
                                                             _,
                                                             cx| {
                                                                this.set_backdrop_opacity_from_position(
                                                                    ev.event.position.x,
                                                                    true,
                                                                    cx,
                                                                );
                                                            },
                                                        ),
                                                    )
                                                    .on_mouse_up(
                                                        MouseButton::Left,
                                                        cx.listener(
                                                            |this, _: &MouseUpEvent, _, cx| {
                                                                this.finish_backdrop_opacity_drag(
                                                                    cx,
                                                                );
                                                            },
                                                        ),
                                                    )
                                                    .on_mouse_up_out(
                                                        MouseButton::Left,
                                                        cx.listener(
                                                            |this, _: &MouseUpEvent, _, cx| {
                                                                this.finish_backdrop_opacity_drag(
                                                                    cx,
                                                                );
                                                            },
                                                        ),
                                                    )
                                                    .child(
                                                        div()
                                                            .w_full()
                                                            .h(px(4.))
                                                            .rounded(px(999.))
                                                            .bg(solid(p.border))
                                                            .overflow_hidden()
                                                            .child(
                                                                div()
                                                                    .h_full()
                                                                    .w(relative(progress))
                                                                    .bg(solid(p.accent_primary)),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .top(px(6.))
                                                            .left(relative(progress))
                                                            .ml(px(-6.))
                                                            .w(px(12.))
                                                            .h(px(12.))
                                                            .rounded(px(999.))
                                                            .bg(solid(p.accent_primary))
                                                            .border_2()
                                                            .border_color(solid(p.bg_base)),
                                                    )
                                                    .child(
                                                        canvas(
                                                            move |bounds, _, _| {
                                                                slider_bounds.set(Some(bounds));
                                                            },
                                                            |_, _, _, _| {},
                                                        )
                                                        .absolute()
                                                        .inset_0(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .w(px(40.))
                                                    .flex_shrink_0()
                                                    .text_right()
                                                    .font_family("Consolas")
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(solid(p.text_primary))
                                                    .child(opacity_label),
                                            ),
                                    ),
                            )
                        })
                }))
                // File & Folder Icon Style selector (Windows Shell icons / Linux Freedesktop icon themes)
                .child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(setting_label(
                            "File & Folder Icons",
                            match ws.settings.icon_style {
                                IconStyle::SystemFiles => {
                                    if is_windows {
                                        "System icons for files while keeping File Manager vector folders."
                                    } else {
                                        "Freedesktop icon theme for files (configure icon_theme in config.toml) with vector folders."
                                    }
                                }
                                IconStyle::SystemAll => {
                                    if is_windows {
                                        "Native Windows icons for both files and folders."
                                    } else {
                                        "Freedesktop icon theme for both files and folders (Papirus, Adwaita, Breeze, etc.)."
                                    }
                                }
                                IconStyle::Minimal => {
                                    "Built-in minimalist vector icons for all files and folders."
                                }
                            },
                            p,
                        ))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_1p5()
                                .child(choice_pill(
                                    "icon-style-sys-files",
                                    "System Files",
                                    ws.settings.icon_style == IconStyle::SystemFiles,
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_icon_style(IconStyle::SystemFiles, cx);
                                    }),
                                ))
                                .child(choice_pill(
                                    "icon-style-sys-all",
                                    if is_windows {
                                        "System (+ Windows Folders)"
                                    } else {
                                        "System (+ Theme Folders)"
                                    },
                                    ws.settings.icon_style == IconStyle::SystemAll,
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_icon_style(IconStyle::SystemAll, cx);
                                    }),
                                ))
                                .child(choice_pill(
                                    "icon-style-minimal",
                                    "Minimal",
                                    ws.settings.icon_style == IconStyle::Minimal,
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_icon_style(IconStyle::Minimal, cx);
                                    }),
                                )),
                        ),
                )
                // Size unit
                .child(
                    h_flex()
                        .p_3()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(setting_label(
                            "Size Units",
                            "Choose binary (KiB/MiB) or decimal (KB/MB) formatting.",
                            p,
                        ))
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_1()
                                .child(choice_pill(
                                    "unit-bin",
                                    "Binary",
                                    ws.settings.size_unit == SizeUnit::Binary,
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_size_unit(SizeUnit::Binary, cx);
                                    }),
                                ))
                                .child(choice_pill(
                                    "unit-dec",
                                    "Decimal",
                                    ws.settings.size_unit == SizeUnit::Decimal,
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_size_unit(SizeUnit::Decimal, cx);
                                    }),
                                )),
                        ),
                )
                // Default view mode
                .child(
                    h_flex()
                        .p_3()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(setting_label(
                            "Default View Mode",
                            "Layout used when opening new tabs or split panes.",
                            p,
                        ))
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_1()
                                .child(choice_pill(
                                    "dvm-columns",
                                    "Columns",
                                    ws.settings.default_view_mode == ViewMode::Columns,
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_default_view_mode(ViewMode::Columns, cx);
                                    }),
                                ))
                                .child(choice_pill(
                                    "dvm-details",
                                    "Details",
                                    ws.settings.default_view_mode == ViewMode::Details,
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_default_view_mode(ViewMode::Details, cx);
                                    }),
                                ))
                                .child(choice_pill(
                                    "dvm-grid",
                                    "Grid",
                                    ws.settings.default_view_mode == ViewMode::Grid,
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_default_view_mode(ViewMode::Grid, cx);
                                    }),
                                ))
                                .child(choice_pill(
                                    "dvm-compact",
                                    "Compact",
                                    ws.settings.default_view_mode == ViewMode::Compact,
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_default_view_mode(ViewMode::Compact, cx);
                                    }),
                                )),
                        ),
                ),
        )
}
