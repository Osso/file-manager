//! The resolved colour palette: built-in themes and accents, then `[colors]` overrides.

use super::*;
use pi_theme::noctalia::{self, Accent};

thread_local! {
    // All windows resolve their palettes on the GPUI thread. Never read disk during render.
    static DESKTOP_ACCENT: std::cell::Cell<Option<Accent>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn desktop_accent(preset: AccentPreset) -> Option<Accent> {
    DESKTOP_ACCENT
        .get()
        .filter(|_| preset == AccentPreset::System)
}

/// Keep the last valid pair through an incomplete write. Deletion restores the preset.
pub(crate) fn refresh_desktop_accent() -> bool {
    let Some(path) = noctalia::colors_path() else {
        return false;
    };
    match noctalia::read_accent(&path) {
        Ok(accent) => DESKTOP_ACCENT.replace(accent) != accent,
        Err(error) => {
            eprintln!("file-manager: {error:#}");
            false
        }
    }
}

/// Adjusts the brightness of a `0x00RRGGBB` color by `delta` (`-1.0..=1.0`) for auto-derived
/// hover/active accent states when a user overrides only `[colors].accent` in `config.toml`.
fn shift_hex_luminance(hex: u32, delta: f32) -> u32 {
    let r = ((hex >> 16) & 0xff) as f32;
    let g = ((hex >> 8) & 0xff) as f32;
    let b = (hex & 0xff) as f32;
    let adj = |ch: f32| -> u32 {
        let next = if delta >= 0.0 {
            ch + (255.0 - ch) * delta
        } else {
            ch * (1.0 + delta)
        };
        next.round().clamp(0.0, 255.0) as u32
    };
    (adj(r) << 16) | (adj(g) << 8) | adj(b)
}

/// Picks crisp black or white foreground text over an arbitrary custom accent hex color.
fn contrast_fg_for_hex(hex: u32) -> u32 {
    let r = ((hex >> 16) & 0xff) as f32 / 255.0;
    let g = ((hex >> 8) & 0xff) as f32 / 255.0;
    let b = (hex & 0xff) as f32 / 255.0;
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luma > 0.56 { 0x111111 } else { 0xffffff }
}

/// Resolved flat surface, text, semantic, accent, and syntax palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub is_dark: bool,
    pub bg_base: u32,
    pub bg_surface: u32,
    pub bg_elevated: u32,
    pub bg_hover: u32,
    pub border_subtle: u32,
    pub border: u32,
    pub resize_hover: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
    pub text_muted: u32,
    pub accent_primary: u32,
    pub accent_hover: u32,
    pub accent_active: u32,
    pub accent_fg: u32,
    pub status_success: u32,
    pub status_warning: u32,
    pub status_error: u32,
    pub status_info: u32,
    pub status_violet: u32,
    pub media_video: u32,
    pub media_audio: u32,
    pub syntax_keyword: u32,
    pub syntax_string: u32,
    pub syntax_comment: u32,
    pub syntax_type: u32,
    pub syntax_number: u32,
    pub danger_hover: u32,
    pub danger_active: u32,
    pub danger_fg: u32,
}

impl Palette {
    /// Root window canvas background: solid when opaque, fully transparent when translucent
    /// so child panels never double-stack alpha over the root.
    #[inline]
    pub fn window_bg(self) -> Hsla {
        solid(self.bg_base)
    }

    /// Pane wrapper container background: transparent when translucent so the navbar, file canvas,
    /// and footer each paint a single clean layer.
    #[inline]
    pub fn pane_container_bg(self) -> Hsla {
        solid(self.bg_base)
    }

    /// Top window titlebar / tab bar strip surface.
    #[inline]
    pub fn header_bg(self) -> Hsla {
        solid(self.bg_elevated)
    }

    /// Left sidebar glass rail surface.
    #[inline]
    pub fn sidebar_bg(self) -> Hsla {
        solid(self.bg_surface)
    }

    /// Pane navigation bar and bottom status footer surface.
    #[inline]
    pub fn chrome_bg(self) -> Hsla {
        solid(self.bg_surface)
    }

    /// Primary folder content surface (Details, Grid, Compact, Home, Disk Analyzer).
    #[inline]
    pub fn canvas_bg(self) -> Hsla {
        solid(self.bg_base)
    }

    /// Elevated strip surface (e.g. Details table column header bar).
    #[inline]
    pub fn elevated_bg(self) -> Hsla {
        solid(self.bg_elevated)
    }

    /// Interactive card surface over the main canvas (Home folders and drives).
    #[inline]
    pub fn card_bg(self) -> Hsla {
        solid(self.bg_surface)
    }

    /// Hovered card / grid tile surface over the main canvas.
    #[inline]
    pub fn card_hover_bg(self) -> Hsla {
        solid(self.bg_elevated)
    }

    /// Recessed input / pill container surface (address bar, quick filter, active tab).
    #[inline]
    pub fn input_bg(self) -> Hsla {
        solid(self.bg_base)
    }

    /// Subtle translucent hover highlight for rows, sidebar items, and toolbar buttons.
    #[inline]
    pub fn hover_bg(self) -> Hsla {
        solid(self.bg_hover)
    }

    /// Virtualized row outer gutter wrapper: transparent when translucent to avoid double-stacking.
    #[inline]
    pub fn row_outer_bg(self) -> Hsla {
        solid(self.bg_base)
    }

    /// Even row fill inside Details/Compact views.
    #[inline]
    pub fn row_even_bg(self) -> Hsla {
        solid(self.bg_base)
    }

    /// Subtle alternating zebra stripe inside Details view.
    #[inline]
    pub fn row_odd_bg(self) -> Hsla {
        solid(self.bg_surface)
    }

    /// 1px structural divider / panel cut line (delicate glass hairline when translucent).
    #[inline]
    pub fn border_cut(self) -> Hsla {
        solid(self.border_subtle)
    }

    /// The accent as text or an icon.
    pub fn accent_text(self) -> u32 {
        self.readable_shade(self.accent_primary)
    }

    /// `color` for text or an icon. On a light theme it is darkened as far as small text on the
    /// sidebar, the darkest plain surface, needs.
    pub fn readable_shade(self, color: u32) -> u32 {
        if self.is_dark {
            return color;
        }
        let shade = gpui_widgets::readable(solid(color), self.sidebar_bg());
        u32::from(gpui_kit::Rgba::from(shade)) >> 8
    }

    /// Modal scrim opacity tuned per luminance mode so modals feel balanced in dark & light.
    #[inline]
    pub fn backdrop_alpha(self) -> f32 {
        if self.is_dark { 0.64 } else { 0.32 }
    }
}

/// Resolves the active `Palette` from the chosen `ThemePreset`, `AccentPreset` and OS mode.
pub fn resolve_palette(theme: ThemePreset, accent: AccentPreset, system_is_dark: bool) -> Palette {
    let is_dark = theme.resolves_dark(system_is_dark);
    let surfaces = match (theme, is_dark) {
        (ThemePreset::ObsidianDark, _) => OBSIDIAN_DARK,
        (ThemePreset::PiDark, _) | (ThemePreset::PiSystem, true) => PI_DARK,
        (ThemePreset::PiSystem, false) => PI_LIGHT,
        (_, true) => FILES_DARK,
        (_, false) => FILES_LIGHT,
    };
    Palette {
        accent_primary: accent.primary_hex_for(is_dark),
        accent_hover: accent.hover_hex_for(is_dark),
        accent_active: accent.active_hex_for(is_dark),
        accent_fg: accent.text_on_accent_hex_for(is_dark),
        ..surfaces
    }
}

/// Obsidian Dark (Neutral Carbon Black) flat surface palette
/// The accent fields are filled in by [`resolve_palette`].
const OBSIDIAN_DARK: Palette = Palette {
    is_dark: true,
    bg_base: 0x09090b,
    bg_surface: 0x111113,
    bg_elevated: 0x18181b,
    bg_hover: 0x202024,
    border_subtle: 0x27272a,
    border: 0x323236,
    resize_hover: 0x3f3f46,
    text_primary: 0xf4f4f5,
    text_secondary: 0xa1a1aa,
    text_muted: 0x71717a,
    accent_primary: 0,
    accent_hover: 0,
    accent_active: 0,
    accent_fg: 0,
    status_success: 0x34d399,
    status_warning: 0xfbbf24,
    status_error: 0xf87171,
    status_info: 0x60a5fa,
    status_violet: 0xa78bfa,
    media_video: 0xf472b6,
    media_audio: 0x38bdf8,
    syntax_keyword: 0xa78bfa,
    syntax_string: 0x34d399,
    syntax_comment: 0x71717a,
    syntax_type: 0x60a5fa,
    syntax_number: 0xfbbf24,
    danger_hover: 0xef4444,
    danger_active: 0xdc2626,
    danger_fg: 0x09090b,
};

/// pi-desktop's "pi Dark" (the shared pi-theme crate); its translucent white
/// borders and hovers are flattened onto the background.
/// The accent fields are filled in by [`resolve_palette`].
const PI_DARK: Palette = Palette {
    is_dark: true,
    bg_base: pi::BACKGROUND,
    bg_surface: pi::SURFACE,
    bg_elevated: 0x333333,
    bg_hover: pi::over(pi::HOVER_RGBA, pi::BACKGROUND),
    border_subtle: pi::over(pi::BORDER_RGBA, pi::BACKGROUND),
    border: 0x404040,
    resize_hover: 0x4d4d4d,
    text_primary: pi::FOREGROUND,
    text_secondary: pi::SECONDARY_TEXT,
    text_muted: pi::MUTED_TEXT,
    accent_primary: 0,
    accent_hover: 0,
    accent_active: 0,
    accent_fg: 0,
    status_success: pi::SUCCESS,
    status_warning: pi::WARNING,
    status_error: pi::DANGER,
    status_info: pi::INFO,
    status_violet: 0xa78bfa,
    media_video: 0xf472b6,
    media_audio: 0x38bdf8,
    syntax_keyword: 0xa78bfa,
    syntax_string: pi::SUCCESS,
    syntax_comment: pi::MUTED_TEXT,
    syntax_type: pi::INFO,
    syntax_number: pi::WARNING,
    danger_hover: pi::DANGER_BACKGROUND,
    danger_active: 0xe0353e,
    danger_fg: 0xffffff,
};

/// pi-theme's "pi Light" (`assets/theme.json`), with the same roles as [`PI_DARK`].
/// The accent fields are filled in by [`resolve_palette`].
const PI_LIGHT: Palette = Palette {
    is_dark: false,
    bg_base: 0xfafafa,
    bg_surface: 0xf0f0f0,
    bg_elevated: 0xffffff,
    bg_hover: pi::over(0x0000000a, 0xfafafa),
    border_subtle: pi::over(0x0000001f, 0xfafafa),
    border: pi::over(0x00000026, 0xfafafa),
    resize_hover: pi::over(0x00000047, 0xfafafa),
    text_primary: 0x1c1c1c,
    text_secondary: 0x3a3a3a,
    text_muted: 0x666666,
    accent_primary: 0,
    accent_hover: 0,
    accent_active: 0,
    accent_fg: 0,
    status_success: 0x007a55,
    status_warning: 0x8f5a00,
    status_error: 0xc8242c,
    status_info: 0x1d5fd1,
    status_violet: 0x7c3aed,
    media_video: 0xc2185b,
    media_audio: 0x0e7490,
    syntax_keyword: 0x7c3aed,
    syntax_string: 0x007a55,
    syntax_comment: 0x666666,
    syntax_type: 0x1d5fd1,
    syntax_number: 0x8f5a00,
    danger_hover: 0xd92d36,
    danger_active: 0xb01f27,
    danger_fg: 0xffffff,
};

/// Fluent / WinUI 3 Files Dark palette (deep matte-black surface hierarchy with Files accents & semantics)
/// The accent fields are filled in by [`resolve_palette`].
const FILES_DARK: Palette = Palette {
    is_dark: true,
    bg_base: 0x111111,
    bg_surface: 0x0b0b0b,
    bg_elevated: 0x161616,
    bg_hover: 0x1f1f1f,
    border_subtle: 0x222222,
    border: 0x2d2d2d,
    resize_hover: 0x3f3f3f,
    text_primary: 0xffffff,
    text_secondary: 0xcecece,
    text_muted: 0x949494,
    accent_primary: 0,
    accent_hover: 0,
    accent_active: 0,
    accent_fg: 0,
    status_success: 0x6ccb5f,
    status_warning: 0xfce100,
    status_error: 0xff99a4,
    status_info: 0x50c0ff,
    status_violet: 0xc586c0,
    media_video: 0xf472b6,
    media_audio: 0x50c0ff,
    syntax_keyword: 0xc586c0,
    syntax_string: 0xce9178,
    syntax_comment: 0x6a9955,
    syntax_type: 0x9cdcfe,
    syntax_number: 0xfce100,
    danger_hover: 0xf87171,
    danger_active: 0xef4444,
    danger_fg: 0x111111,
};

/// Fluent / WinUI 3 Files Light palette (composited solid tokens from files-community/Files)
/// The accent fields are filled in by [`resolve_palette`].
const FILES_LIGHT: Palette = Palette {
    is_dark: false,
    bg_base: 0xfafafa,
    bg_surface: 0xf2f2f2,
    bg_elevated: 0xffffff,
    bg_hover: 0xeaeaea,
    border_subtle: 0xe3e3e3,
    border: 0xd1d1d1,
    resize_hover: 0xb8b8b8,
    text_primary: 0x1a1a1a,
    text_secondary: 0x5f5f5f,
    text_muted: 0x858585,
    accent_primary: 0,
    accent_hover: 0,
    accent_active: 0,
    accent_fg: 0,
    status_success: 0x0f7b0f,
    status_warning: 0x9d5d00,
    status_error: 0xc42b1c,
    status_info: 0x0070cb,
    status_violet: 0xaf00db,
    media_video: 0xc2185b,
    media_audio: 0x0070cb,
    syntax_keyword: 0xaf00db,
    syntax_string: 0xa31515,
    syntax_comment: 0x008000,
    syntax_type: 0x0451a5,
    syntax_number: 0x9d5d00,
    danger_hover: 0xa82315,
    danger_active: 0x8d1d12,
    danger_fg: 0xffffff,
};

/// Resolves the active `Palette` from `AppSettings`, an optional external `theme_file` mode
/// override, and merged `[colors]` hex overrides.
pub fn resolve_palette_with_overrides(
    settings: &AppSettings,
    colors: &ColorOverrides,
    theme_mode_override: Option<bool>,
    system_is_dark: bool,
) -> Palette {
    let effective_theme = match theme_mode_override {
        Some(true) if !settings.theme.resolves_dark(true) => ThemePreset::FilesDark,
        Some(false) if settings.theme.resolves_dark(false) => ThemePreset::FilesLight,
        _ => settings.theme,
    };
    let effective_sys_dark = theme_mode_override.unwrap_or(system_is_dark);
    let mut p = resolve_palette(effective_theme, settings.accent, effective_sys_dark);
    if let Some(dark) = theme_mode_override {
        p.is_dark = dark;
    }
    apply_color_overrides(&mut p, colors);
    apply_accent_overrides(&mut p, colors, desktop_accent(settings.accent));
    p
}

/// Which config override wins over the saved Theme and Accent pills, one note per row
/// `(theme, accent)`: the Theme row follows `theme_mode_override` (only a theme_file sets
/// it); the Accent row follows `effective_colors.accent`, where inline `[colors]` wins over
/// the theme file, so the theme file is named only when inline `[colors]` has no accent.
/// `None` means the saved pill decides. The part before the em dash names the source; the
/// part after it names the value the override forces.
pub fn override_notes(
    effective_colors: &ColorOverrides,
    inline_colors: &ColorOverrides,
    theme_mode_override: Option<bool>,
    active_theme_name: Option<&str>,
) -> (Option<String>, Option<String>) {
    let theme_file = active_theme_name.unwrap_or("theme_file");
    let theme_note = theme_mode_override.map(|dark| {
        let mode = if dark { "dark" } else { "light" };
        format!("Overridden by theme_file \"{theme_file}\" — forces {mode} mode")
    });
    let accent_note = effective_colors.accent.map(|hex| {
        let source = if inline_colors.accent.is_some() {
            "Overridden by [colors] in config.toml".to_string()
        } else {
            format!("Overridden by theme_file \"{theme_file}\"")
        };
        format!("{source} — #{hex:06x}")
    });
    (theme_note, accent_note)
}

#[test]
fn only_system_follows_noctalia_on_every_theme() {
    let desktop = Accent {
        color: 0xe6b450,
        foreground: 0x0b0e14,
    };
    let previous = DESKTOP_ACCENT.replace(Some(desktop));
    for theme in ThemePreset::ALL {
        for dark in [true, false] {
            let pair = |accent| {
                let settings = AppSettings {
                    theme,
                    accent,
                    ..Default::default()
                };
                let p = resolve_palette_with_overrides(&settings, &settings.colors, None, dark);
                (p.accent_primary, p.accent_fg)
            };
            assert_eq!(
                pair(AccentPreset::System),
                (desktop.color, desktop.foreground)
            );
            assert_eq!(pair(AccentPreset::PiBlue), (0x366ffb, 0xffffff));
            let files_blue = AccentPreset::FilesBlue.primary_hex_for(theme.resolves_dark(dark));
            assert_eq!(pair(AccentPreset::FilesBlue).0, files_blue);
        }
    }
    DESKTOP_ACCENT.set(previous);
}

/// `[colors]` values in place of the theme's, except the accent family.
fn apply_color_overrides(p: &mut Palette, colors: &ColorOverrides) {
    p.bg_base = colors.bg_base.unwrap_or(p.bg_base);
    p.bg_surface = colors.bg_surface.unwrap_or(p.bg_surface);
    p.bg_elevated = colors.bg_elevated.unwrap_or(p.bg_elevated);
    p.bg_hover = colors.bg_hover.unwrap_or(p.bg_hover);
    p.border_subtle = colors.border_subtle.unwrap_or(p.border_subtle);
    p.border = colors.border.unwrap_or(p.border);
    p.resize_hover = colors.resize_hover.unwrap_or(p.resize_hover);
    p.text_primary = colors.text_primary.unwrap_or(p.text_primary);
    p.text_secondary = colors.text_secondary.unwrap_or(p.text_secondary);
    p.text_muted = colors.text_muted.unwrap_or(p.text_muted);
    p.status_success = colors.status_success.unwrap_or(p.status_success);
    p.status_warning = colors.status_warning.unwrap_or(p.status_warning);
    p.status_error = colors.status_error.unwrap_or(p.status_error);
    p.status_info = colors.status_info.unwrap_or(p.status_info);
    p.status_violet = colors.status_violet.unwrap_or(p.status_violet);
    p.media_video = colors.media_video.unwrap_or(p.media_video);
    p.media_audio = colors.media_audio.unwrap_or(p.media_audio);
    p.syntax_keyword = colors.syntax_keyword.unwrap_or(p.syntax_keyword);
    p.syntax_string = colors.syntax_string.unwrap_or(p.syntax_string);
    p.syntax_comment = colors.syntax_comment.unwrap_or(p.syntax_comment);
    p.syntax_type = colors.syntax_type.unwrap_or(p.syntax_type);
    p.syntax_number = colors.syntax_number.unwrap_or(p.syntax_number);
    p.danger_hover = colors.danger_hover.unwrap_or(p.danger_hover);
    p.danger_active = colors.danger_active.unwrap_or(p.danger_active);
    p.danger_fg = colors.danger_fg.unwrap_or(p.danger_fg);
}

/// An explicit accent replaces the entire desktop pair, including its text colour.
pub(super) fn apply_accent_overrides(
    p: &mut Palette,
    colors: &ColorOverrides,
    desktop: Option<Accent>,
) {
    let desktop = desktop.filter(|_| colors.accent.is_none());
    if let Some(v) = colors.accent.or(desktop.map(|a| a.color)) {
        p.accent_primary = v;
        p.accent_hover = colors
            .accent_hover
            .unwrap_or_else(|| shift_hex_luminance(v, if p.is_dark { 0.14 } else { -0.14 }));
        p.accent_active = colors
            .accent_active
            .unwrap_or_else(|| shift_hex_luminance(v, if p.is_dark { -0.16 } else { -0.24 }));
        p.accent_fg = colors
            .accent_fg
            .or(desktop.map(|a| a.foreground))
            .unwrap_or_else(|| contrast_fg_for_hex(v));
    } else {
        p.accent_hover = colors.accent_hover.unwrap_or(p.accent_hover);
        p.accent_active = colors.accent_active.unwrap_or(p.accent_active);
        p.accent_fg = colors.accent_fg.unwrap_or(p.accent_fg);
    }
}
