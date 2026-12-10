//! Appearance, theme and icon options.

use super::*;

pub(super) fn render_appearance_section(
    ws: &Workspace,
    p: Palette,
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
                .rounded(cx.theme().radius_lg)
                .bg(solid(p.bg_base))
                .border_1()
                .border_color(solid(p.border_subtle))
                .overflow_hidden()
                // Live-reloaded config.toml bar (custom colors, theme_file, fonts, scripts)
                .child(render_config_controls(
                    ws,
                    p,
                    cx,
                    config_status_note,
                    custom_color_count,
                ))
                // UI Scale & Grid Tile Size (configurable here and in config.toml)
                .child(render_interface_size(ws, p, cx))
                .child(render_grid_tile_size(ws, p, cx))
                // Theme Palette selector (Files System / Files Dark / Files Light / Obsidian)
                .child(render_theme_palette(ws, p, cx, theme_subtitle))
                // Accent selector (Files colors first, then Obsidian colors)
                .child(render_accent_palette(ws, p, cx))
                // File & Folder Icon Style selector (Freedesktop icon themes)
                .child(render_icon_style(ws, p, cx))
                // Size unit
                .child(render_size_units(ws, p, cx))
                // Default view mode
                .child(render_default_view(ws, p, cx)),
        )
}

fn render_config_controls(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
    config_status_note: SharedString,
    custom_color_count: usize,
) -> impl IntoElement + use<> {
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
                        .secondary()
                        .label("Reload")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.request_config_reload(window, cx);
                        })),
                )
                .child(
                    Button::new("settings-open-config-dir")
                        .with_size(Size::XSmall)
                        .secondary()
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
                                .secondary()
                                .label("Reset Custom Colors")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clear_custom_color_overrides(window, cx);
                                })),
                        )
                    },
                ),
        )
}

fn render_interface_size(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    v_flex()
        .p_3()
        .gap_2()
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(setting_label(
            "Interface Size",
            "Scales text, toolbar, buttons, rows and icons in all windows (also interface_size in config.toml).",
            p,
        ))
        .child(
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .children(file_manager_core::InterfaceSize::ALL.into_iter().map(|size| {
                    let id: SharedString = format!("interface-size-{}", size.as_toml_str()).into();
                    choice_pill(
                        id,
                        size.label(),
                        ws.settings.interface_size == size,
                        p,
                        cx.listener(move |this, _, window, cx| {
                            this.set_interface_size(size, window, cx);
                        }), cx,
                    )
                })),
        )
}

fn render_grid_tile_size(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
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
                        let id: SharedString = format!("grid-size-{px_size}").into();
                        choice_pill(
                            id,
                            label,
                            ws.settings.grid_item_size == px_size,
                            p,
                            cx.listener(move |this, _, _, cx| {
                                this.set_grid_item_size(px_size, cx);
                            }),
                            cx,
                        )
                    }),
                )
                .when(
                    !matches!(ws.settings.grid_item_size, 92 | 116 | 144 | 168),
                    |el| {
                        let custom_lbl: SharedString =
                            format!("Custom ({}px)", ws.settings.grid_item_size).into();
                        el.child(custom_value_pill(custom_lbl, p, cx))
                    },
                ),
        )
}

fn render_theme_palette(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
    theme_subtitle: SharedString,
) -> impl IntoElement + use<> {
    let ring = cx.theme().ring;
    v_flex()
        .p_3()
        .gap_2()
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(setting_label_shared("Theme Palette", theme_subtitle, p))
        .child(
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .children(ThemePreset::ALL.into_iter().map(|preset| {
                    let active = ws.settings.theme == preset;
                    let (swatch_bg, swatch_border) =
                        theme_swatch_colors(preset, ws.system_is_dark, p.accent_primary);

                    gpui_kit::base::Button::new(preset.label())
                        .px_2p5()
                        .py_1()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .rounded(cx.theme().radius)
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
                        .hover(move |s| if active { s } else { s.bg(solid(p.bg_hover)) })
                        .line_height(gpui_kit::phi())
                        .focus_visible(move |s| s.border_color(ring))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_theme(preset, cx);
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
                })),
        )
}

/// The `(background, border)` of the dot beside a theme's name: its background and accent.
/// System follows the desktop's light or dark, with the current accent.
fn theme_swatch_colors(preset: ThemePreset, system_is_dark: bool, accent: u32) -> (u32, u32) {
    match preset {
        ThemePreset::FilesSystem if system_is_dark => (0x111111, accent),
        ThemePreset::FilesSystem => (0xfafafa, accent),
        ThemePreset::FilesDark => (0x111111, 0x50c0ff),
        ThemePreset::FilesLight => (0xfafafa, 0x0070cb),
        ThemePreset::ObsidianDark => (0x09090b, 0x34d399),
        ThemePreset::PiDark => (pi_theme::colors::BACKGROUND, pi_theme::colors::PRIMARY),
    }
}

fn render_accent_palette(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let ring = cx.theme().ring;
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
        .child(
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .children(AccentPreset::ALL.into_iter().map(|preset| {
                    let active = ws.settings.accent == preset;
                    let dot_hex = preset.primary_hex_for(p.is_dark);

                    gpui_kit::base::Button::new(preset.label())
                        .px_2()
                        .py_1()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .rounded(cx.theme().radius)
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
                        .hover(move |s| if active { s } else { s.bg(solid(p.bg_hover)) })
                        .line_height(gpui_kit::phi())
                        .focus_visible(move |s| s.border_color(ring))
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
                })),
        )
}

fn render_icon_style(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    v_flex()
        .p_3()
        .gap_2()
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(setting_label(
            "File & Folder Icons",
            match ws.settings.icon_style {
                IconStyle::SystemFiles => {
                    "Freedesktop icon theme for files (configure icon_theme in config.toml) with vector folders."
                }
                IconStyle::SystemAll => {
                    "Freedesktop icon theme for both files and folders (Papirus, Adwaita, Breeze, etc.)."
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
                    }), cx,
                ))
                .child(choice_pill(
                    "icon-style-sys-all",
                    "System (+ Theme Folders)",
                    ws.settings.icon_style == IconStyle::SystemAll,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.set_icon_style(IconStyle::SystemAll, cx);
                    }), cx,
                ))
                .child(choice_pill(
                    "icon-style-minimal",
                    "Minimal",
                    ws.settings.icon_style == IconStyle::Minimal,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.set_icon_style(IconStyle::Minimal, cx);
                    }), cx,
                )),
        )
}

fn render_size_units(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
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
                    cx,
                ))
                .child(choice_pill(
                    "unit-dec",
                    "Decimal",
                    ws.settings.size_unit == SizeUnit::Decimal,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.set_size_unit(SizeUnit::Decimal, cx);
                    }),
                    cx,
                )),
        )
}

fn render_default_view(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    h_flex()
        .p_3()
        .items_center()
        .justify_between()
        .gap_3()
        .child(setting_label(
            "Default View Mode",
            "Layout used when opening new tabs.",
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
                    cx,
                ))
                .child(choice_pill(
                    "dvm-details",
                    "Details",
                    ws.settings.default_view_mode == ViewMode::Details,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.set_default_view_mode(ViewMode::Details, cx);
                    }),
                    cx,
                ))
                .child(choice_pill(
                    "dvm-grid",
                    "Grid",
                    ws.settings.default_view_mode == ViewMode::Grid,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.set_default_view_mode(ViewMode::Grid, cx);
                    }),
                    cx,
                ))
                .child(choice_pill(
                    "dvm-compact",
                    "Compact",
                    ws.settings.default_view_mode == ViewMode::Compact,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.set_default_view_mode(ViewMode::Compact, cx);
                    }),
                    cx,
                )),
        )
}

fn custom_value_pill(label: SharedString, p: Palette, cx: &gpui_kit::App) -> impl IntoElement {
    div()
        .px_2p5()
        .py_1()
        .rounded(cx.theme().radius)
        .bg(soft_tint(p.accent_primary, 0.14))
        .border_1()
        .border_color(solid(p.accent_primary))
        .text_xs()
        .font_medium()
        .text_color(solid(p.accent_primary))
        .child(label)
}
