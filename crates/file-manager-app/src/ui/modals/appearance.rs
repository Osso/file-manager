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
    let config_status_note: SharedString = if let Some(err) = ws.config_warning() {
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

    let wp = gpui_widgets::Palette::of(cx);
    v_flex()
        .gap_2()
        .child(section_heading("APPEARANCE", p))
        .child(
            v_flex()
                .plate(&wp)
                .rounded(cx.theme().radius_lg)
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
                .xsmall()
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
    Button::new(id).xsmall().secondary().label(label)
}

fn render_interface_size(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let workspace = cx.entity();
    let options = file_manager_core::InterfaceSize::ALL
        .into_iter()
        .map(|size| (size, SharedString::from(size.label())));
    setting_section(p)
        .child(setting_label(
            "Interface Size",
            "Scales text, toolbar, buttons, rows and icons in all windows (also interface_size in config.toml).",
            p,
        ))
        .child(gpui_widgets::segmented(
            "interface-size",
            &gpui_widgets::Palette::of(cx),
            options,
            ws.settings.interface_size,
            move |size, window, cx| {
                workspace.update(cx, |this, cx| {
                    this.set_interface_size(size, window, cx);
                });
            },
        ))
}

fn render_grid_tile_size(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    setting_section(p)
        .child(setting_label(
            "Grid Tile Size",
            "Controls card, icon, and thumbnail size in Grid view (grid_item_size in config.toml).",
            p,
        ))
        .child(grid_size_picker(ws.settings.grid_item_size, cx))
}

fn grid_size_picker(current: u16, cx: &mut Context<Workspace>) -> gpui_kit::Div {
    let workspace = cx.entity();
    let wp = gpui_widgets::Palette::of(cx);
    let options = GRID_TILE_SIZES
        .into_iter()
        .map(|(px_size, label)| (px_size, SharedString::from(label)));
    let picker = gpui_widgets::segmented(
        "grid-tile-size",
        &wp,
        options,
        current,
        move |px_size, _, cx| {
            workspace.update(cx, |this, cx| this.set_grid_item_size(px_size, cx));
        },
    )
    .flex_wrap();
    let custom = !GRID_TILE_SIZES
        .iter()
        .any(|(px_size, _)| *px_size == current);
    h_flex()
        .flex_wrap()
        .gap_1p5()
        .child(picker)
        .when(custom, |el| {
            el.child(gpui_widgets::pill(
                &wp,
                format!("Custom ({current}px)"),
                wp.accent,
            ))
        })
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
                    theme_button(preset, ws.settings.theme == preset, swatch, cx)
                })),
        )
}

/// A theme's button: its swatch `(background, border)` dot and short name.
fn theme_button(
    preset: ThemePreset,
    active: bool,
    (swatch_bg, swatch_border): (u32, u32),
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    Button::new(preset.label())
        .small()
        .secondary()
        .selected(active)
        .label(preset.short_label())
        .icon(
            swatch_dot(swatch_bg)
                .border_1()
                .border_color(solid(swatch_border)),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_theme(preset, cx);
        }))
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
    let preview = crate::theme::resolve_palette(preset, AccentPreset::FilesBlue, system_is_dark);
    let background = preview.bg_base;
    let border = match preset {
        ThemePreset::FilesSystem => accent,
        ThemePreset::FilesDark | ThemePreset::FilesLight => preview.accent_primary,
        ThemePreset::ObsidianDark => AccentPreset::Emerald.primary_hex_for(true),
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
        Some(note) => note.into(),
        None => "System follows Noctalia. Choose a color to keep it across themes.".into(),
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

/// An accent's button: a dot of its colour and its short name, held when chosen.
fn accent_button(
    preset: AccentPreset,
    active: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let dot_hex = crate::theme::desktop_accent(preset)
        .map_or_else(|| preset.primary_hex_for(p.is_dark), |accent| accent.color);
    Button::new(preset.label())
        .small()
        .secondary()
        .selected(active)
        .label(preset.short_label())
        .icon(swatch_dot(dot_hex))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_accent(preset, cx);
        }))
}

fn render_icon_style(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let workspace = cx.entity();
    let options = ICON_STYLES.map(|(style, label)| (style, SharedString::from(label)));
    setting_section(p)
        .child(setting_label(
            "File & Folder Icons",
            icon_style_note(ws.settings.icon_style),
            p,
        ))
        .child(gpui_widgets::segmented(
            "icon-style",
            &gpui_widgets::Palette::of(cx),
            options,
            ws.settings.icon_style,
            move |style, _, cx| {
                workspace.update(cx, |this, cx| this.set_icon_style(style, cx));
            },
        ))
}

const ICON_STYLES: [(IconStyle, &str); 3] = [
    (IconStyle::SystemFiles, "System Files"),
    (IconStyle::SystemAll, "System (+ Theme Folders)"),
    (IconStyle::Minimal, "Minimal"),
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

/// A row with its label on the left and its choice control on the right.
fn setting_choice_row(
    title: &'static str,
    subtitle: &'static str,
    control: gpui_kit::Div,
    p: Palette,
) -> gpui_kit::Div {
    h_flex()
        .p_3()
        .items_center()
        .justify_between()
        .gap_3()
        .child(setting_label(title, subtitle, p))
        .child(control.flex_shrink_0())
}

fn render_size_units(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let workspace = cx.entity();
    let options = [
        (SizeUnit::Binary, SharedString::from("Binary")),
        (SizeUnit::Decimal, SharedString::from("Decimal")),
    ];
    let control = gpui_widgets::segmented(
        "size-unit",
        &gpui_widgets::Palette::of(cx),
        options,
        ws.settings.size_unit,
        move |unit, _, cx| {
            workspace.update(cx, |this, cx| this.set_size_unit(unit, cx));
        },
    )
    .w(gpui_widgets::dp(180.));
    setting_choice_row(
        "Size Units",
        "Choose binary (KiB/MiB) or decimal (KB/MB) formatting.",
        control,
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
    let workspace = cx.entity();
    let options = [
        ViewMode::Columns,
        ViewMode::Details,
        ViewMode::Grid,
        ViewMode::Compact,
    ]
    .map(|mode| (mode, mode.label().into()));
    let control = gpui_widgets::segmented(
        "default-view-mode",
        &gpui_widgets::Palette::of(cx),
        options,
        ws.settings.default_view_mode,
        move |mode, _, cx| {
            workspace.update(cx, |this, cx| this.set_default_view_mode(mode, cx));
        },
    )
    .w(gpui_widgets::dp(330.));
    setting_choice_row(
        "Default View Mode",
        "Layout used when opening new tabs.",
        control,
        p,
    )
}

/// The Grid tile sizes offered, in pixels; another size from config.toml shows as Custom.
const GRID_TILE_SIZES: [(u16, &str); 4] = [
    (92, "Small (92px)"),
    (116, "Default (116px)"),
    (144, "Large (144px)"),
    (168, "XL (168px)"),
];
