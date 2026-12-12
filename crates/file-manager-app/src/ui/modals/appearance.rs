//! Appearance, theme and icon options.

use super::*;
use file_manager_core::count_noun;

pub(super) fn render_appearance_section(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let (theme_override_note, accent_override_note) = crate::theme::override_notes(
        &ws.effective_colors,
        &ws.settings.colors,
        ws.theme_mode_override,
        ws.active_theme_name.as_deref(),
    );
    let theme_subtitle: SharedString = if ws.settings.theme == ThemePreset::FilesSystem {
        let mode_label = if ws.system_is_dark { "Dark" } else { "Light" };
        format!("Follows OS system mode using the Files palette (currently {mode_label}).").into()
    } else {
        "Files palettes appear first, followed by Obsidian Dark.".into()
    };
    let theme_subtitle = match theme_override_note {
        Some(note) => format!("{theme_subtitle}\n{note}").into(),
        None => theme_subtitle,
    };

    let config_path_display: SharedString = file_manager_core::AppSettings::config_path()
        .to_string_lossy()
        .into_owned()
        .into();
    let custom_color_count = ws.effective_colors.active_count();
    let config_status_note: SharedString = if let Some(ref err) = ws.config_error {
        format!("Config warning: {err}").into()
    } else if let Some(ref name) = ws.active_theme_name {
        let overrides = count_noun(custom_color_count, "color override");
        format!("Live-reloaded TOML · Active theme file: {name} ({overrides})").into()
    } else if custom_color_count > 0 {
        let overrides = count_noun(custom_color_count, "custom [colors] override");
        format!("Live-reloaded TOML · {overrides} active").into()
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
                // Live-reloaded config.toml bar (custom colors, theme_file, fonts)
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
                .child(render_accent_palette(ws, p, cx, accent_override_note))
                // File & Folder Icon Style selector (Freedesktop icon themes)
                .child(render_icon_style(ws, p, cx))
                // Size unit
                .child(render_size_units(ws, p, cx))
                // Default view mode
                .child(render_default_view(ws, p, cx)),
        )
}

/// A settings row with a rule under it.
fn setting_section(p: Palette) -> gpui_kit::Div {
    v_flex()
        .p_3()
        .gap_2()
        .border_b_1()
        .border_color(solid(p.border_subtle))
}

fn render_config_controls(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
    config_status_note: SharedString,
    custom_color_count: usize,
) -> impl IntoElement + use<> {
    // A theme_file that could not be read is still set and can be reset.
    let has_custom_colors = ws.active_theme_name.is_some()
        || custom_color_count > 0
        || ws.settings.theme_file.is_some();
    setting_section(p)
        .child(setting_label_shared(
            "Configuration File (config.toml)",
            config_status_note,
            p,
        ))
        .child(config_buttons(has_custom_colors, cx))
}

/// Open config.toml, Reload, Open Config Folder, and Reset Custom Colors when any are set.
fn config_buttons(
    has_custom_colors: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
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
            config_button("settings-reload-config-toml", "Reload").on_click(cx.listener(
                |this, _, window, cx| {
                    this.request_config_reload(window, cx);
                },
            )),
        )
        .child(
            config_button("settings-open-config-dir", "Open Config Folder").on_click(cx.listener(
                |this, _, window, cx| {
                    this.open_config_folder(window, cx);
                },
            )),
        )
        .when(has_custom_colors, |el| {
            el.child(
                config_button("settings-clear-custom-colors", "Reset Custom Colors").on_click(
                    cx.listener(|this, _, window, cx| {
                        this.clear_custom_color_overrides(window, cx);
                    }),
                ),
            )
        })
}

fn config_button(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .with_size(Size::XSmall)
        .secondary()
        .label(label)
}

fn render_interface_size(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    setting_section(p)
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
    let current = ws.settings.grid_item_size;
    let pills = grid_size_pills(current, p, cx);
    let custom = !GRID_TILE_SIZES
        .iter()
        .any(|(px_size, _)| *px_size == current);
    setting_section(p)
        .child(setting_label(
            "Grid Tile Size",
            "Controls card, icon, and thumbnail size in Grid view (grid_item_size in config.toml).",
            p,
        ))
        .child(
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .children(pills)
                .when(custom, |el| {
                    let custom_lbl: SharedString = format!("Custom ({current}px)").into();
                    el.child(custom_value_pill(custom_lbl, p, cx))
                }),
        )
}

fn grid_size_pills(
    current: u16,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Vec<gpui_kit::AnyElement> {
    GRID_TILE_SIZES
        .into_iter()
        .map(|(px_size, label)| {
            let id: SharedString = format!("grid-size-{px_size}").into();
            choice_pill(
                id,
                label,
                current == px_size,
                p,
                cx.listener(move |this, _, _, cx| {
                    this.set_grid_item_size(px_size, cx);
                }),
                cx,
            )
            .into_any_element()
        })
        .collect()
}

fn render_theme_palette(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
    theme_subtitle: SharedString,
) -> impl IntoElement + use<> {
    setting_section(p)
        .child(setting_label_shared("Theme Palette", theme_subtitle, p))
        .child(
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .children(ThemePreset::ALL.into_iter().map(|preset| {
                    let swatch = theme_swatch_colors(preset, ws.system_is_dark, p.accent_primary);
                    theme_button(preset, ws.settings.theme == preset, swatch, p, cx)
                })),
        )
}

/// A theme's button: its swatch `(background, border)` dot and short name.
fn theme_button(
    preset: ThemePreset,
    active: bool,
    (swatch_bg, swatch_border): (u32, u32),
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let text = if active {
        p.accent_primary
    } else {
        p.text_primary
    };
    palette_chip(preset.label(), active, p.accent_primary, p, cx)
        .px_2p5()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_theme(preset, cx);
        }))
        .child(
            swatch_dot(swatch_bg)
                .border_1()
                .border_color(solid(swatch_border)),
        )
        .child(
            div()
                .text_xs()
                .font_medium()
                .text_color(solid(text))
                .child(preset.short_label()),
        )
}

/// A theme or accent button: tinted and outlined in `tint` when `active`.
fn palette_chip(
    id: &'static str,
    active: bool,
    tint: u32,
    p: Palette,
    cx: &gpui_kit::App,
) -> gpui_kit::base::Button {
    let ring = cx.theme().ring;
    let (bg, border) = if active {
        (soft_tint(tint, 0.14), tint)
    } else {
        (solid(p.bg_surface), p.border_subtle)
    };
    gpui_kit::base::Button::new(id)
        .py_1()
        .flex()
        .items_center()
        .gap_1p5()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(bg)
        .border_1()
        .border_color(solid(border))
        .hover(move |s| if active { s } else { s.bg(solid(p.bg_hover)) })
        .line_height(gpui_kit::phi())
        .focus_visible(move |s| s.border_color(ring))
}

/// The 10 px round colour dot of a theme or accent button.
fn swatch_dot(color: u32) -> gpui_kit::Div {
    div()
        .w(px(10.))
        .h(px(10.))
        .rounded(px(999.))
        .bg(solid(color))
}

/// The `(background, border)` of the dot beside a theme's name: the theme's background, and
/// its own accent (System: the current one).
fn theme_swatch_colors(preset: ThemePreset, system_is_dark: bool, accent: u32) -> (u32, u32) {
    let background =
        crate::theme::resolve_palette(preset, AccentPreset::default(), system_is_dark).bg_base;
    let border = match preset {
        ThemePreset::FilesSystem => accent,
        ThemePreset::FilesDark => 0x50c0ff,
        ThemePreset::FilesLight => 0x0070cb,
        ThemePreset::ObsidianDark => 0x34d399,
        ThemePreset::PiDark => pi_theme::colors::PRIMARY,
    };
    (background, border)
}

fn render_accent_palette(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
    override_note: Option<String>,
) -> impl IntoElement + use<> {
    let subtitle: SharedString = match override_note {
        Some(note) => {
            format!("Files accents appear first, followed by Obsidian accents.\n{note}").into()
        }
        None => "Files accents appear first, followed by Obsidian accents.".into(),
    };
    setting_section(p)
        .child(setting_label_shared("Accent Color", subtitle, p))
        .child(
            h_flex().flex_wrap().gap_1p5().children(
                AccentPreset::ALL
                    .into_iter()
                    .map(|preset| accent_button(preset, ws.settings.accent == preset, p, cx)),
            ),
        )
}

/// An accent's button: a dot of its colour and its short name, tinted by it when chosen.
fn accent_button(
    preset: AccentPreset,
    active: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let dot_hex = preset.primary_hex_for(p.is_dark);
    palette_chip(preset.label(), active, dot_hex, p, cx)
        .px_2()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_accent(preset, cx);
        }))
        .child(swatch_dot(dot_hex))
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_primary))
                .child(preset.short_label()),
        )
}

fn render_icon_style(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let pills = ICON_STYLES.map(|(id, label, style)| {
        choice_pill(
            id,
            label,
            ws.settings.icon_style == style,
            p,
            cx.listener(move |this, _, _, cx| {
                this.set_icon_style(style, cx);
            }),
            cx,
        )
    });
    setting_section(p)
        .child(setting_label(
            "File & Folder Icons",
            icon_style_note(ws.settings.icon_style),
            p,
        ))
        .child(h_flex().flex_wrap().gap_1p5().children(pills))
}

const ICON_STYLES: [(&str, &str, IconStyle); 3] = [
    (
        "icon-style-sys-files",
        "System Files",
        IconStyle::SystemFiles,
    ),
    (
        "icon-style-sys-all",
        "System (+ Theme Folders)",
        IconStyle::SystemAll,
    ),
    ("icon-style-minimal", "Minimal", IconStyle::Minimal),
];

fn icon_style_note(style: IconStyle) -> &'static str {
    match style {
        IconStyle::SystemFiles => {
            "Freedesktop icon theme for files (configure icon_theme in config.toml) with vector folders."
        }
        IconStyle::SystemAll => {
            "Freedesktop icon theme for both files and folders (Papirus, Adwaita, Breeze, etc.)."
        }
        IconStyle::Minimal => "Built-in minimalist vector icons for all files and folders.",
    }
}

/// A row with its label on the left and its choices on the right.
fn setting_choice_row(
    title: &'static str,
    subtitle: &'static str,
    pills: impl IntoIterator<Item = impl IntoElement>,
    p: Palette,
) -> gpui_kit::Div {
    h_flex()
        .p_3()
        .items_center()
        .justify_between()
        .gap_3()
        .child(setting_label(title, subtitle, p))
        .child(h_flex().flex_shrink_0().gap_1().children(pills))
}

fn render_size_units(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let units = [
        ("unit-bin", "Binary", SizeUnit::Binary),
        ("unit-dec", "Decimal", SizeUnit::Decimal),
    ];
    let pills = units.map(|(id, label, unit)| {
        choice_pill(
            id,
            label,
            ws.settings.size_unit == unit,
            p,
            cx.listener(move |this, _, _, cx| {
                this.set_size_unit(unit, cx);
            }),
            cx,
        )
    });
    setting_choice_row(
        "Size Units",
        "Choose binary (KiB/MiB) or decimal (KB/MB) formatting.",
        pills,
        p,
    )
    .border_b_1()
    .border_color(solid(p.border_subtle))
}

fn render_default_view(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let modes = [
        ("dvm-columns", "Columns", ViewMode::Columns),
        ("dvm-details", "Details", ViewMode::Details),
        ("dvm-grid", "Grid", ViewMode::Grid),
        ("dvm-compact", "Compact", ViewMode::Compact),
    ];
    let pills = modes.map(|(id, label, mode)| {
        choice_pill(
            id,
            label,
            ws.settings.default_view_mode == mode,
            p,
            cx.listener(move |this, _, _, cx| {
                this.set_default_view_mode(mode, cx);
            }),
            cx,
        )
    });
    setting_choice_row(
        "Default View Mode",
        "Layout used when opening new tabs.",
        pills,
        p,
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

/// The Grid tile sizes offered, in pixels; another size from config.toml shows as Custom.
const GRID_TILE_SIZES: [(u16, &str); 4] = [
    (92, "Small (92px)"),
    (116, "Default (116px)"),
    (144, "Large (144px)"),
    (168, "XL (168px)"),
];
