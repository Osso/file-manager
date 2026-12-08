//! Deserialize and apply sectioned and flat TOML configuration.

use super::{ColorOverrides, CustomScript, GroupBy};
use crate::entry::{KnownFolderKind, ViewMode};
use crate::settings::{
    AccentPreset, AppSettings, IconStyle, SidebarSection, SizeUnit, ThemePreset, WindowBackdrop,
};
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TomlConfigDocument {
    appearance: Option<TomlAppearance>,
    colors: Option<ColorOverrides>,
    layout: Option<TomlLayout>,
    behavior: Option<TomlBehavior>,
    tools: Option<TomlTools>,
    scripts: Option<Vec<CustomScript>>,
    // Flat fallback keys (if a user writes unsectioned keys at top-level)
    theme: Option<ThemePreset>,
    accent: Option<AccentPreset>,
    theme_file: Option<String>,
    window_backdrop: Option<WindowBackdrop>,
    backdrop_opacity: Option<u8>,
    icon_style: Option<IconStyle>,
    icon_theme: Option<String>,
    font_family: Option<String>,
    mono_font_family: Option<String>,
    font_size_px: Option<u8>,
    mono_font_size_px: Option<u8>,
    ui_scale_pct: Option<u16>,
    grid_item_size: Option<u16>,
    radius: Option<u8>,
    row_radius: Option<u8>,
    size_unit: Option<SizeUnit>,
    default_view_mode: Option<ViewMode>,
    default_group_by: Option<GroupBy>,
    show_tabs: Option<bool>,
    show_brand_title: Option<bool>,
    show_hidden_files: Option<bool>,
    show_file_extensions: Option<bool>,
    show_sidebar: Option<bool>,
    show_inspector: Option<bool>,
    calculate_folder_sizes: Option<bool>,
    use_mft_service: Option<bool>,
    replace_default_explorer: Option<bool>,
    intercept_win_e: Option<bool>,
    win_e_new_window: Option<bool>,
    keep_running_in_background: Option<bool>,
    start_minimized_with_windows: Option<bool>,
    native_context_menu_default: Option<bool>,
    restore_tabs_on_startup: Option<bool>,
    sync_gtk_bookmarks: Option<bool>,
    sidebar_section_order: Option<Vec<SidebarSection>>,
    hidden_sidebar_sections: Option<Vec<SidebarSection>>,
    collapsed_sidebar_sections: Option<Vec<SidebarSection>>,
    quick_access_order: Option<Vec<KnownFolderKind>>,
    hidden_quick_access: Option<Vec<KnownFolderKind>>,
    pinned_folders: Option<Vec<PathBuf>>,
    details_col_name: Option<u16>,
    details_col_modified: Option<u16>,
    details_col_type: Option<u16>,
    details_col_size: Option<u16>,
    quicklook_video_muted: Option<bool>,
    quicklook_video_volume: Option<u8>,
    terminal_command: Option<String>,
    editor_command: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TomlAppearance {
    theme: Option<ThemePreset>,
    accent: Option<AccentPreset>,
    theme_file: Option<String>,
    #[serde(alias = "backdrop")]
    window_backdrop: Option<WindowBackdrop>,
    backdrop_opacity: Option<u8>,
    icon_style: Option<IconStyle>,
    icon_theme: Option<String>,
    font_family: Option<String>,
    mono_font_family: Option<String>,
    #[serde(alias = "font_size")]
    font_size_px: Option<u8>,
    #[serde(alias = "mono_font_size")]
    mono_font_size_px: Option<u8>,
    #[serde(alias = "ui_scale")]
    ui_scale_pct: Option<u16>,
    grid_item_size: Option<u16>,
    radius: Option<u8>,
    row_radius: Option<u8>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TomlLayout {
    size_unit: Option<SizeUnit>,
    #[serde(alias = "view_mode")]
    default_view_mode: Option<ViewMode>,
    #[serde(alias = "group_by")]
    default_group_by: Option<GroupBy>,
    show_tabs: Option<bool>,
    show_brand_title: Option<bool>,
    show_hidden_files: Option<bool>,
    show_file_extensions: Option<bool>,
    show_sidebar: Option<bool>,
    show_inspector: Option<bool>,
    sidebar_section_order: Option<Vec<SidebarSection>>,
    hidden_sidebar_sections: Option<Vec<SidebarSection>>,
    collapsed_sidebar_sections: Option<Vec<SidebarSection>>,
    quick_access_order: Option<Vec<KnownFolderKind>>,
    hidden_quick_access: Option<Vec<KnownFolderKind>>,
    pinned_folders: Option<Vec<PathBuf>>,
    details_col_name: Option<u16>,
    details_col_modified: Option<u16>,
    details_col_type: Option<u16>,
    details_col_size: Option<u16>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TomlBehavior {
    calculate_folder_sizes: Option<bool>,
    use_mft_service: Option<bool>,
    replace_default_explorer: Option<bool>,
    intercept_win_e: Option<bool>,
    win_e_new_window: Option<bool>,
    keep_running_in_background: Option<bool>,
    start_minimized_with_windows: Option<bool>,
    native_context_menu_default: Option<bool>,
    restore_tabs_on_startup: Option<bool>,
    sync_gtk_bookmarks: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TomlTools {
    #[serde(alias = "terminal")]
    terminal_command: Option<String>,
    #[serde(alias = "editor")]
    editor_command: Option<String>,
    quicklook_video_muted: Option<bool>,
    quicklook_video_volume: Option<u8>,
}

/// Parses a `config.toml` string (sectioned or flat) into a clamped `AppSettings`.
pub fn parse_config_toml(raw: &str) -> Result<AppSettings, String> {
    let doc: TomlConfigDocument =
        toml::from_str(raw).map_err(|e| format!("TOML syntax error: {e}"))?;
    let mut s = AppSettings::default();

    // Flat top-level keys first (lowest precedence)
    if let Some(v) = doc.theme {
        s.theme = v;
    }
    if let Some(v) = doc.accent {
        s.accent = v;
    }
    if let Some(v) = doc.theme_file {
        s.theme_file = (!v.trim().is_empty()).then_some(v);
    }
    if let Some(v) = doc.window_backdrop {
        s.window_backdrop = v;
    }
    if let Some(v) = doc.backdrop_opacity {
        s.backdrop_opacity = v;
    }
    if let Some(v) = doc.icon_style {
        s.icon_style = v;
    }
    if let Some(v) = doc.icon_theme {
        s.icon_theme = v;
    }
    if let Some(v) = doc.font_family {
        s.font_family = (!v.trim().is_empty()).then_some(v);
    }
    if let Some(v) = doc.mono_font_family {
        s.mono_font_family = (!v.trim().is_empty()).then_some(v);
    }
    if let Some(v) = doc.font_size_px {
        s.font_size_px = v;
    }
    if let Some(v) = doc.mono_font_size_px {
        s.mono_font_size_px = v;
    }
    if let Some(v) = doc.ui_scale_pct {
        s.ui_scale_pct = v;
    }
    if let Some(v) = doc.grid_item_size {
        s.grid_item_size = v;
    }
    if let Some(v) = doc.radius {
        s.radius = v;
    }
    if let Some(v) = doc.row_radius {
        s.row_radius = v;
    }
    if let Some(v) = doc.size_unit {
        s.size_unit = v;
    }
    if let Some(v) = doc.default_view_mode {
        s.default_view_mode = v;
    }
    if let Some(v) = doc.default_group_by {
        s.default_group_by = v;
    }
    if let Some(v) = doc.show_tabs {
        s.show_tabs = v;
    }
    if let Some(v) = doc.show_brand_title {
        s.show_brand_title = v;
    }
    if let Some(v) = doc.show_hidden_files {
        s.show_hidden_files = v;
    }
    if let Some(v) = doc.show_file_extensions {
        s.show_file_extensions = v;
    }
    if let Some(v) = doc.show_sidebar {
        s.show_sidebar = v;
    }
    if let Some(v) = doc.show_inspector {
        s.show_inspector = v;
    }
    if let Some(v) = doc.calculate_folder_sizes {
        s.calculate_folder_sizes = v;
    }
    if let Some(v) = doc.use_mft_service {
        s.use_mft_service = v;
    }
    if let Some(v) = doc.replace_default_explorer {
        s.replace_default_explorer = v;
    }
    if let Some(v) = doc.intercept_win_e {
        s.intercept_win_e = v;
    }
    if let Some(v) = doc.win_e_new_window {
        s.win_e_new_window = v;
    }
    if let Some(v) = doc.keep_running_in_background {
        s.keep_running_in_background = v;
    }
    if let Some(v) = doc.start_minimized_with_windows {
        s.start_minimized_with_windows = v;
    }
    if let Some(v) = doc.native_context_menu_default {
        s.native_context_menu_default = v;
    }
    if let Some(v) = doc.restore_tabs_on_startup {
        s.restore_tabs_on_startup = v;
    }
    if let Some(v) = doc.sync_gtk_bookmarks {
        s.sync_gtk_bookmarks = v;
    }
    if let Some(v) = doc.sidebar_section_order {
        s.sidebar_section_order = v;
    }
    if let Some(v) = doc.hidden_sidebar_sections {
        s.hidden_sidebar_sections = v;
    }
    if let Some(v) = doc.collapsed_sidebar_sections {
        s.collapsed_sidebar_sections = v;
    }
    if let Some(v) = doc.quick_access_order {
        s.quick_access_order = v;
    }
    if let Some(v) = doc.hidden_quick_access {
        s.hidden_quick_access = v;
    }
    if let Some(v) = doc.pinned_folders {
        s.pinned_folders = v;
    }
    if let Some(v) = doc.details_col_name {
        s.details_col_name = v;
    }
    if let Some(v) = doc.details_col_modified {
        s.details_col_modified = v;
    }
    if let Some(v) = doc.details_col_type {
        s.details_col_type = v;
    }
    if let Some(v) = doc.details_col_size {
        s.details_col_size = v;
    }
    if let Some(v) = doc.quicklook_video_muted {
        s.quicklook_video_muted = v;
    }
    if let Some(v) = doc.quicklook_video_volume {
        s.quicklook_video_volume = v;
    }
    if let Some(v) = doc.terminal_command {
        s.terminal_command = v;
    }
    if let Some(v) = doc.editor_command {
        s.editor_command = v;
    }

    // Sectioned keys override flat keys
    if let Some(a) = doc.appearance {
        if let Some(v) = a.theme {
            s.theme = v;
        }
        if let Some(v) = a.accent {
            s.accent = v;
        }
        if let Some(v) = a.theme_file {
            s.theme_file = (!v.trim().is_empty()).then_some(v);
        }
        if let Some(v) = a.window_backdrop {
            s.window_backdrop = v;
        }
        if let Some(v) = a.backdrop_opacity {
            s.backdrop_opacity = v;
        }
        if let Some(v) = a.icon_style {
            s.icon_style = v;
        }
        if let Some(v) = a.icon_theme {
            s.icon_theme = v;
        }
        if let Some(v) = a.font_family {
            s.font_family = (!v.trim().is_empty()).then_some(v);
        }
        if let Some(v) = a.mono_font_family {
            s.mono_font_family = (!v.trim().is_empty()).then_some(v);
        }
        if let Some(v) = a.font_size_px {
            s.font_size_px = v;
        }
        if let Some(v) = a.mono_font_size_px {
            s.mono_font_size_px = v;
        }
        if let Some(v) = a.ui_scale_pct {
            s.ui_scale_pct = v;
        }
        if let Some(v) = a.grid_item_size {
            s.grid_item_size = v;
        }
        if let Some(v) = a.radius {
            s.radius = v;
        }
        if let Some(v) = a.row_radius {
            s.row_radius = v;
        }
    }

    if let Some(c) = doc.colors {
        s.colors = c;
    }

    if let Some(l) = doc.layout {
        if let Some(v) = l.size_unit {
            s.size_unit = v;
        }
        if let Some(v) = l.default_view_mode {
            s.default_view_mode = v;
        }
        if let Some(v) = l.default_group_by {
            s.default_group_by = v;
        }
        if let Some(v) = l.show_tabs {
            s.show_tabs = v;
        }
        if let Some(v) = l.show_brand_title {
            s.show_brand_title = v;
        }
        if let Some(v) = l.show_hidden_files {
            s.show_hidden_files = v;
        }
        if let Some(v) = l.show_file_extensions {
            s.show_file_extensions = v;
        }
        if let Some(v) = l.show_sidebar {
            s.show_sidebar = v;
        }
        if let Some(v) = l.show_inspector {
            s.show_inspector = v;
        }
        if let Some(v) = l.sidebar_section_order {
            s.sidebar_section_order = v;
        }
        if let Some(v) = l.hidden_sidebar_sections {
            s.hidden_sidebar_sections = v;
        }
        if let Some(v) = l.collapsed_sidebar_sections {
            s.collapsed_sidebar_sections = v;
        }
        if let Some(v) = l.quick_access_order {
            s.quick_access_order = v;
        }
        if let Some(v) = l.hidden_quick_access {
            s.hidden_quick_access = v;
        }
        if let Some(v) = l.pinned_folders {
            s.pinned_folders = v;
        }
        if let Some(v) = l.details_col_name {
            s.details_col_name = v;
        }
        if let Some(v) = l.details_col_modified {
            s.details_col_modified = v;
        }
        if let Some(v) = l.details_col_type {
            s.details_col_type = v;
        }
        if let Some(v) = l.details_col_size {
            s.details_col_size = v;
        }
    }

    if let Some(b) = doc.behavior {
        if let Some(v) = b.calculate_folder_sizes {
            s.calculate_folder_sizes = v;
        }
        if let Some(v) = b.use_mft_service {
            s.use_mft_service = v;
        }
        if let Some(v) = b.replace_default_explorer {
            s.replace_default_explorer = v;
        }
        if let Some(v) = b.intercept_win_e {
            s.intercept_win_e = v;
        }
        if let Some(v) = b.win_e_new_window {
            s.win_e_new_window = v;
        }
        if let Some(v) = b.keep_running_in_background {
            s.keep_running_in_background = v;
        }
        if let Some(v) = b.start_minimized_with_windows {
            s.start_minimized_with_windows = v;
        }
        if let Some(v) = b.native_context_menu_default {
            s.native_context_menu_default = v;
        }
        if let Some(v) = b.restore_tabs_on_startup {
            s.restore_tabs_on_startup = v;
        }
        if let Some(v) = b.sync_gtk_bookmarks {
            s.sync_gtk_bookmarks = v;
        }
    }

    if let Some(t) = doc.tools {
        if let Some(v) = t.terminal_command {
            s.terminal_command = v;
        }
        if let Some(v) = t.editor_command {
            s.editor_command = v;
        }
        if let Some(v) = t.quicklook_video_muted {
            s.quicklook_video_muted = v;
        }
        if let Some(v) = t.quicklook_video_volume {
            s.quicklook_video_volume = v;
        }
    }

    if let Some(scripts) = doc.scripts {
        s.scripts = scripts;
    }

    s.clamp_values();
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sectioned_config_toml_with_colors_and_scripts() {
        let raw = r##"
[appearance]
theme = "obsidian_dark"
accent = "violet"
theme_file = "themes/catppuccin.toml"
icon_theme = "Papirus-Dark"
font_family = "Inter"
mono_font_family = "JetBrainsMono Nerd Font"
font_size_px = 16
ui_scale_pct = 110
grid_item_size = 140
radius = 8
row_radius = 10

[colors]
bg_base = "#1e1e2e"
accent = "#cba6f7"
syntax_keyword = "#f38ba8"

[layout]
default_view_mode = "grid"
default_group_by = "date_modified"
show_hidden_files = true

[tools]
terminal_command = "kitty"
editor_command = "nvim"

[[scripts]]
name = "Compress Image"
command = "oxipng"
args = ["-o", "4"]
extensions = ["png"]
target = "files"
terminal = true
"##;
        let s = parse_config_toml(raw).unwrap();
        assert_eq!(s.theme, ThemePreset::ObsidianDark);
        assert_eq!(s.accent, AccentPreset::Violet);
        assert_eq!(s.theme_file.as_deref(), Some("themes/catppuccin.toml"));
        assert_eq!(s.icon_theme, "Papirus-Dark");
        assert_eq!(s.font_family.as_deref(), Some("Inter"));
        assert_eq!(
            s.mono_font_family.as_deref(),
            Some("JetBrainsMono Nerd Font")
        );
        assert_eq!(s.font_size_px, 16);
        assert_eq!(s.ui_scale_pct, 110);
        assert_eq!(s.grid_item_size, 140);
        assert_eq!(s.radius, 8);
        assert_eq!(s.row_radius, 10);
        assert_eq!(s.colors.bg_base, Some(0x1e1e2e));
        assert_eq!(s.colors.accent, Some(0xcba6f7));
        assert_eq!(s.colors.syntax_keyword, Some(0xf38ba8));
        assert_eq!(s.default_view_mode, ViewMode::Grid);
        assert_eq!(s.default_group_by, GroupBy::DateModified);
        assert!(s.show_hidden_files);
        assert_eq!(s.terminal_command, "kitty");
        assert_eq!(s.editor_command, "nvim");
        assert_eq!(s.scripts.len(), 1);
        assert_eq!(s.scripts[0].name, "Compress Image");
        assert!(s.scripts[0].terminal);
    }
}
