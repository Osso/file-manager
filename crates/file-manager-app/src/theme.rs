use std::rc::Rc;

use file_manager_core::{
    AccentPreset, AppSettings, ColorOverrides, DriveKind, FileEntry, FileKind, KnownFolderKind,
    SizeUnit, ThemePreset,
};
use gpui_kit::{
    AnyView, App, Axis, ElementId, Entity, Hsla, MouseButton, SharedString, Window,
    assets::IconName as LucideIcon,
    base::{ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState},
    component::{
        Theme, ThemeColor, ThemeMode,
        input::{Input, InputState},
        tooltip::Tooltip,
    },
    div, hsla,
    prelude::*,
    px, rgb,
};
use pi_theme::colors as pi;

/// Registers pi-desktop's DM Sans (bundled in pi-theme) so `font_family = "DM Sans"`
/// works without a system install.
pub fn register_bundled_fonts(cx: &mut App) {
    if let Err(err) = pi_theme::register_fonts(cx) {
        eprintln!("file-manager: {err:#}");
    }
}

/// Computes the effective GPUI root `rem` / UI font size from `settings.font_size_px`
/// scaled by `settings.interface_size`.
///
/// `gpui-component`'s `Root::render` calls `window.set_rem_size(cx.theme().font_size)` every frame,
/// so both `Theme::font_size` and `window.set_rem_size` must use this exact value.
#[inline]
pub fn effective_rem_size(settings: &AppSettings) -> f32 {
    let base = f32::from(settings.font_size_px.clamp(10, 28)) + 0.5;
    (base * settings.interface_size.scale()).clamp(10.0, 32.0)
}

/// Computes the effective monospace font size scaled by `settings.interface_size`.
#[inline]
pub fn effective_mono_font_size(settings: &AppSettings) -> f32 {
    let base = f32::from(settings.mono_font_size_px.clamp(9, 26)) + 0.5;
    (base * settings.interface_size.scale()).clamp(9.0, 28.0)
}

#[inline]
pub fn solid(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// Returns a translucent flat tint derived from a hex color for soft badges and selection fills.
pub fn soft_tint(hex: u32, alpha: f32) -> Hsla {
    let base: Hsla = rgb(hex).into();
    hsla(base.h, base.s, base.l, alpha)
}

/// Builds a `gpui-kit` `Tooltip` showing a full path, clamped to the current window width so
/// long paths remain readable even when the window is narrowed.
pub fn path_tooltip(path: SharedString, window: &mut Window, cx: &mut App) -> AnyView {
    let max_w = (f32::from(window.viewport_size().width) - 40.0).clamp(180.0, 680.0);
    Tooltip::new(path).max_w(px(max_w)).build(window, cx)
}

/// Crisp 1px flat panel cut divider at rest; expands cleanly to 2px on hover or drag.
pub fn crisp_resize_handle_appearance(palette: Palette) -> ResizeHandleRenderer {
    Rc::new(move |handle: &ResizeHandleContext, _, _| {
        let axis = handle.axis();
        let (color, thick) = match handle.state() {
            ResizeHandleState::Idle => (palette.border_cut(), false),
            ResizeHandleState::Hovered => (solid(palette.resize_hover), true),
            ResizeHandleState::Pressed | ResizeHandleState::Dragging => {
                (solid(palette.accent_primary), true)
            }
        };

        Some(
            div()
                .flex_none()
                .bg(color)
                .map(|d| match (axis, thick) {
                    (Axis::Horizontal, false) => d.w(px(1.)).h_full(),
                    (Axis::Horizontal, true) => d.w(px(2.)).h_full(),
                    (Axis::Vertical, false) => d.h(px(1.)).w_full(),
                    (Axis::Vertical, true) => d.h(px(2.)).w_full(),
                })
                .into_any_element(),
        )
    })
}

/// Applies the active flat theme palette together with custom typography and corner-radius
/// settings from `config.toml` (`font_family`, `mono_font_family`, `font_size_px`, `radius`, etc.).
pub fn apply_theme(p: Palette, settings: &AppSettings, cx: &mut App) {
    Theme::change(
        if p.is_dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    Theme::update(cx, |theme| style_theme(theme, p, settings));
}

/// The flat theme of `p` and the shape and font settings, onto `theme`.
fn style_theme(theme: &mut Theme, p: Palette, settings: &AppSettings) {
    apply_shape_and_fonts(theme, settings);
    let c = &mut theme.colors;
    apply_base_colors(c, p);
    apply_button_colors(c, p);
    apply_panel_colors(c, p);
}

/// The theme's own UI and monospace families, as it had them before settings first named
/// others: what a family removed from config.toml goes back to.
static DEFAULT_FONTS: std::sync::OnceLock<(SharedString, SharedString)> =
    std::sync::OnceLock::new();

/// No shadows or focus rings; the corner radii, font sizes and font families of `settings`
/// (none or a blank family: the theme's default).
fn apply_shape_and_fonts(theme: &mut Theme, settings: &AppSettings) {
    theme.shadow = false;
    theme.focus_ring = false;
    theme.radius = px(f32::from(settings.radius));
    theme.radius_lg = px(f32::from(settings.row_radius));
    theme.font_size = px(effective_rem_size(settings));
    theme.mono_font_size = px(effective_mono_font_size(settings));
    let (sans, mono) =
        DEFAULT_FONTS.get_or_init(|| (theme.font_family.clone(), theme.mono_font_family.clone()));
    theme.font_family = chosen_family(settings.font_family.as_deref(), sans);
    theme.mono_font_family = chosen_family(settings.mono_font_family.as_deref(), mono);
}

/// The configured `family`, trimmed, or `default` when it is unset or blank.
fn chosen_family(family: Option<&str>, default: &SharedString) -> SharedString {
    match family.map(str::trim) {
        Some(family) if !family.is_empty() => SharedString::from(family.to_string()),
        _ => default.clone(),
    }
}

/// Window text and borders, selection, muted and accent fills, the primary and danger colors.
fn apply_base_colors(c: &mut ThemeColor, p: Palette) {
    let primary = solid(p.accent_primary);
    let border = p.border_cut();
    let fg = solid(p.text_primary);
    c.background = p.canvas_bg();
    c.foreground = fg;
    c.border = border;
    c.input = border;
    c.caret = primary;
    c.ring = primary;
    c.selection = soft_tint(p.accent_primary, if p.is_dark { 0.22 } else { 0.16 });
    c.drag_border = primary;
    c.drop_target = p.hover_bg();

    c.muted = solid(p.bg_elevated);
    c.muted_foreground = solid(p.text_secondary);
    c.accent = p.hover_bg();
    c.accent_foreground = fg;

    c.primary = primary;
    c.primary_hover = solid(p.accent_hover);
    c.primary_active = solid(p.accent_active);
    c.primary_foreground = solid(p.accent_fg);

    c.danger = solid(p.status_error);
    c.danger_hover = solid(p.danger_hover);
    c.danger_active = solid(p.danger_active);
    c.danger_foreground = solid(p.danger_fg);
}

/// The plain, primary, secondary and danger buttons.
fn apply_button_colors(c: &mut ThemeColor, p: Palette) {
    let fg = solid(p.text_primary);
    c.button = solid(p.bg_elevated);
    c.button_hover = p.hover_bg();
    c.button_active = p.hover_bg();
    c.button_foreground = fg;

    c.button_primary = solid(p.accent_primary);
    c.button_primary_hover = solid(p.accent_hover);
    c.button_primary_active = solid(p.accent_active);
    c.button_primary_foreground = solid(p.accent_fg);

    // Secondary (text) buttons: filled with the strong border color so they read as
    // buttons on every surface, including the elevated header bars.
    let button_fill = solid(p.border);
    let button_fill_hover = solid(p.resize_hover);
    c.secondary = button_fill;
    c.secondary_hover = button_fill_hover;
    c.secondary_active = button_fill_hover;
    c.secondary_foreground = fg;
    c.button_secondary = button_fill;
    c.button_secondary_hover = button_fill_hover;
    c.button_secondary_active = button_fill_hover;
    c.button_secondary_foreground = fg;

    c.button_danger = solid(p.status_error);
    c.button_danger_hover = solid(p.danger_hover);
    c.button_danger_active = solid(p.danger_active);
    c.button_danger_foreground = solid(p.danger_fg);
}

/// Popovers, the sidebar, lists, tabs, title and status bars, scrollbars, switches and links.
fn apply_panel_colors(c: &mut ThemeColor, p: Palette) {
    let bg_surface = p.sidebar_bg();
    let bg_elevated = solid(p.bg_elevated);
    let border = p.border_cut();
    let fg = solid(p.text_primary);
    let primary = solid(p.accent_primary);
    c.popover = bg_elevated;
    c.popover_foreground = fg;

    c.sidebar = bg_surface;
    c.sidebar_foreground = fg;
    c.sidebar_border = border;
    c.sidebar_accent = bg_elevated;
    c.sidebar_accent_foreground = fg;
    c.sidebar_primary = primary;
    c.sidebar_primary_foreground = solid(p.accent_fg);

    c.list = bg_surface;
    c.list_even = bg_surface;
    c.list_head = bg_elevated;
    c.list_hover = bg_elevated;
    c.list_active = bg_elevated;
    c.list_active_border = primary;
    c.list_highlight_foreground = primary;

    apply_bar_colors(c, p);

    c.switch = p.hover_bg();
    c.switch_thumb = fg;
    c.link = primary;
    c.link_hover = solid(p.accent_hover);
    c.link_active = solid(p.accent_active);
}

/// The tab bar and tabs, the title and status bars, and the scrollbars.
fn apply_bar_colors(c: &mut ThemeColor, p: Palette) {
    let bg_elevated = solid(p.bg_elevated);
    let border = p.border_cut();
    c.tab_bar = bg_elevated;
    c.tab_bar_segmented = p.sidebar_bg();
    c.tab = bg_elevated;
    c.tab_foreground = solid(p.text_secondary);
    c.tab_active = p.canvas_bg();
    c.tab_active_foreground = solid(p.text_primary);

    c.title_bar = p.header_bg();
    c.title_bar_border = border;
    c.status_bar = p.chrome_bg();
    c.status_bar_border = border;

    c.scrollbar = p.canvas_bg();
    c.scrollbar_thumb = solid(p.border);
    c.scrollbar_thumb_hover = solid(p.resize_hover);
}

/// Wraps a borderless single-line `Input` so clicks anywhere in its vertical height focus it.
pub fn full_hit_input(
    id: impl Into<ElementId>,
    state: &Entity<InputState>,
    input: Input,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let target = state.clone();
    div()
        .id(id)
        .h_full()
        .flex()
        .items_center()
        .cursor_text()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            if !window.default_prevented() {
                target.update(cx, |s, cx| s.focus(window, cx));
                window.prevent_default();
            }
        })
        .child(input.h_full().py_0())
}

/// Returns the semantic Lucide icon and flat accent color for a file category.
pub fn file_kind_visual(kind: FileKind, p: Palette) -> (LucideIcon, u32) {
    match kind {
        FileKind::Folder => (LucideIcon::Folder, p.accent_primary),
        FileKind::Image => (LucideIcon::FileImage, p.status_violet),
        FileKind::Video => (LucideIcon::Film, p.media_video),
        FileKind::Audio => (LucideIcon::Music, p.media_audio),
        FileKind::Code => (LucideIcon::FileCode, p.status_info),
        FileKind::Document => (LucideIcon::FileText, p.text_primary),
        FileKind::Archive => (LucideIcon::FileArchive, p.status_warning),
        FileKind::Executable => (LucideIcon::Package, p.status_success),
        FileKind::Symlink => (LucideIcon::Link, p.status_info),
        FileKind::Other => (LucideIcon::File, p.text_secondary),
    }
}

pub fn known_folder_icon(kind: KnownFolderKind) -> LucideIcon {
    match kind {
        KnownFolderKind::Desktop => LucideIcon::Monitor,
        KnownFolderKind::Downloads => LucideIcon::Download,
        KnownFolderKind::Documents => LucideIcon::FileText,
        KnownFolderKind::Pictures => LucideIcon::Image,
        KnownFolderKind::Music => LucideIcon::Music,
        KnownFolderKind::Videos => LucideIcon::Film,
    }
}

pub fn drive_kind_icon(kind: DriveKind) -> LucideIcon {
    match kind {
        DriveKind::Fixed => LucideIcon::HardDrive,
        DriveKind::Removable => LucideIcon::Usb,
        DriveKind::Network => LucideIcon::Network,
        DriveKind::Optical => LucideIcon::Disc,
    }
}

pub fn usage_bar_color(fraction: f32, p: Palette) -> u32 {
    if fraction >= 0.92 {
        p.status_error
    } else if fraction >= 0.80 {
        p.status_warning
    } else {
        p.accent_primary
    }
}

/// The entry's size as shown in lists, "≥ 1.2 GB" for a folder some of which could not be
/// read; `None` when no size is known.
pub fn format_entry_size(entry: &FileEntry, unit: SizeUnit) -> Option<String> {
    let size = format_size(entry.size?, unit);
    Some(if entry.is_size_partial() {
        format!("≥ {size}")
    } else {
        size
    })
}

pub fn format_size(bytes: u64, unit: SizeUnit) -> String {
    let (base, suffixes): (f64, [&str; 6]) = match unit {
        SizeUnit::Binary => (1024.0, ["B", "KiB", "MiB", "GiB", "TiB", "PiB"]),
        SizeUnit::Decimal => (1000.0, ["B", "KB", "MB", "GB", "TB", "PB"]),
    };
    if bytes < base as u64 {
        return format!("{bytes} B");
    }
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= base && idx + 1 < suffixes.len() {
        val /= base;
        idx += 1;
    }
    // At least three significant digits, judged after rounding (binary values from 1000 to
    // 1023 keep four): 1023.9 KiB is "1.00 MiB", not "1024 KiB", and 99.96 KB is "100 KB",
    // not "100.0 KB".
    if val.round() >= base && idx + 1 < suffixes.len() {
        val /= base;
        idx += 1;
    }
    let decimals = if val >= 99.95 {
        0
    } else if val >= 9.995 {
        1
    } else {
        2
    };
    format!("{val:.decimals$} {}", suffixes[idx])
}

/// `"1 item"`, `"1,234 items"`: a grouped count followed by the singular or plural noun.
/// `count` items, or `count`+ when `more` were not counted ("10,000+ items").
pub fn count_items(count: usize, more: bool) -> String {
    if more {
        format!("{}+ items", format_count(count as u64))
    } else {
        count_noun(count, "item")
    }
}

pub fn count_noun(count: usize, noun: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{} {noun}{plural}", format_count(count as u64))
}

pub fn format_count(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// `YYYY-MM-DD HH:MM` in local time, using the zone offset in effect at `unix_secs`
/// (so DST is respected). jiff caches the system zone, re-checking it every five minutes.
pub fn format_timestamp(unix_secs: i64) -> String {
    format_timestamp_in(unix_secs, &jiff::tz::TimeZone::system())
}

/// `YYYY-MM-DD HH:MM` of `unix_secs` in `tz` (before 1970 too); "—" for none (0) or out of
/// range.
fn format_timestamp_in(unix_secs: i64, tz: &jiff::tz::TimeZone) -> String {
    match jiff::Timestamp::from_second(unix_secs) {
        Ok(time) if unix_secs != 0 => tz.to_datetime(time).strftime("%Y-%m-%d %H:%M").to_string(),
        _ => "—".to_string(),
    }
}

mod palette;
#[cfg(test)]
mod tests;

pub use palette::{Palette, override_notes, resolve_palette, resolve_palette_with_overrides};
