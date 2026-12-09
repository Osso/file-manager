//! Deserialize and apply sectioned and flat TOML configuration.

use super::{ColorOverrides, CustomScript, GroupBy};
use crate::entry::{KnownFolderKind, ViewMode};
use crate::settings::{
    AccentPreset, AppSettings, IconStyle, InterfaceSize, SidebarSection, SizeUnit, ThemePreset,
    WindowBackdrop,
};
use serde::Deserialize;
use std::collections::BTreeMap;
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
    favorite_keys: Option<BTreeMap<String, PathBuf>>,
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
    interface_size: Option<InterfaceSize>,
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
    interface_size: Option<InterfaceSize>,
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
    let defaults = AppSettings::default();
    // Sectioned keys take precedence over flat top-level keys.
    let appearance = doc.appearance.unwrap_or_default();
    let layout = doc.layout.unwrap_or_default();
    let behavior = doc.behavior.unwrap_or_default();
    let tools = doc.tools.unwrap_or_default();
    let mut settings = AppSettings {
        theme: appearance.theme.or(doc.theme).unwrap_or(defaults.theme),
        accent: appearance.accent.or(doc.accent).unwrap_or(defaults.accent),
        theme_file: appearance
            .theme_file
            .or(doc.theme_file)
            .map(nonblank_string)
            .unwrap_or(defaults.theme_file),
        window_backdrop: appearance
            .window_backdrop
            .or(doc.window_backdrop)
            .unwrap_or(defaults.window_backdrop),
        backdrop_opacity: appearance
            .backdrop_opacity
            .or(doc.backdrop_opacity)
            .unwrap_or(defaults.backdrop_opacity),
        icon_style: appearance
            .icon_style
            .or(doc.icon_style)
            .unwrap_or(defaults.icon_style),
        icon_theme: appearance
            .icon_theme
            .or(doc.icon_theme)
            .unwrap_or(defaults.icon_theme),
        font_family: appearance
            .font_family
            .or(doc.font_family)
            .map(nonblank_string)
            .unwrap_or(defaults.font_family),
        mono_font_family: appearance
            .mono_font_family
            .or(doc.mono_font_family)
            .map(nonblank_string)
            .unwrap_or(defaults.mono_font_family),
        font_size_px: appearance
            .font_size_px
            .or(doc.font_size_px)
            .unwrap_or(defaults.font_size_px),
        mono_font_size_px: appearance
            .mono_font_size_px
            .or(doc.mono_font_size_px)
            .unwrap_or(defaults.mono_font_size_px),
        interface_size: appearance
            .interface_size
            .or(doc.interface_size)
            .unwrap_or(defaults.interface_size),
        grid_item_size: appearance
            .grid_item_size
            .or(doc.grid_item_size)
            .unwrap_or(defaults.grid_item_size),
        radius: appearance.radius.or(doc.radius).unwrap_or(defaults.radius),
        row_radius: appearance
            .row_radius
            .or(doc.row_radius)
            .unwrap_or(defaults.row_radius),
        size_unit: layout
            .size_unit
            .or(doc.size_unit)
            .unwrap_or(defaults.size_unit),
        default_view_mode: layout
            .default_view_mode
            .or(doc.default_view_mode)
            .unwrap_or(defaults.default_view_mode),
        default_group_by: layout
            .default_group_by
            .or(doc.default_group_by)
            .unwrap_or(defaults.default_group_by),
        show_tabs: layout
            .show_tabs
            .or(doc.show_tabs)
            .unwrap_or(defaults.show_tabs),
        show_brand_title: layout
            .show_brand_title
            .or(doc.show_brand_title)
            .unwrap_or(defaults.show_brand_title),
        show_hidden_files: layout
            .show_hidden_files
            .or(doc.show_hidden_files)
            .unwrap_or(defaults.show_hidden_files),
        show_file_extensions: layout
            .show_file_extensions
            .or(doc.show_file_extensions)
            .unwrap_or(defaults.show_file_extensions),
        show_sidebar: layout
            .show_sidebar
            .or(doc.show_sidebar)
            .unwrap_or(defaults.show_sidebar),
        show_inspector: layout
            .show_inspector
            .or(doc.show_inspector)
            .unwrap_or(defaults.show_inspector),
        sidebar_section_order: layout
            .sidebar_section_order
            .or(doc.sidebar_section_order)
            .unwrap_or(defaults.sidebar_section_order),
        hidden_sidebar_sections: layout
            .hidden_sidebar_sections
            .or(doc.hidden_sidebar_sections)
            .unwrap_or(defaults.hidden_sidebar_sections),
        collapsed_sidebar_sections: layout
            .collapsed_sidebar_sections
            .or(doc.collapsed_sidebar_sections)
            .unwrap_or(defaults.collapsed_sidebar_sections),
        quick_access_order: layout
            .quick_access_order
            .or(doc.quick_access_order)
            .unwrap_or(defaults.quick_access_order),
        hidden_quick_access: layout
            .hidden_quick_access
            .or(doc.hidden_quick_access)
            .unwrap_or(defaults.hidden_quick_access),
        pinned_folders: layout
            .pinned_folders
            .or(doc.pinned_folders)
            .unwrap_or(defaults.pinned_folders),
        details_col_name: layout
            .details_col_name
            .or(doc.details_col_name)
            .unwrap_or(defaults.details_col_name),
        details_col_modified: layout
            .details_col_modified
            .or(doc.details_col_modified)
            .unwrap_or(defaults.details_col_modified),
        details_col_type: layout
            .details_col_type
            .or(doc.details_col_type)
            .unwrap_or(defaults.details_col_type),
        details_col_size: layout
            .details_col_size
            .or(doc.details_col_size)
            .unwrap_or(defaults.details_col_size),
        calculate_folder_sizes: behavior
            .calculate_folder_sizes
            .or(doc.calculate_folder_sizes)
            .unwrap_or(defaults.calculate_folder_sizes),
        use_mft_service: behavior
            .use_mft_service
            .or(doc.use_mft_service)
            .unwrap_or(defaults.use_mft_service),
        replace_default_explorer: behavior
            .replace_default_explorer
            .or(doc.replace_default_explorer)
            .unwrap_or(defaults.replace_default_explorer),
        intercept_win_e: behavior
            .intercept_win_e
            .or(doc.intercept_win_e)
            .unwrap_or(defaults.intercept_win_e),
        win_e_new_window: behavior
            .win_e_new_window
            .or(doc.win_e_new_window)
            .unwrap_or(defaults.win_e_new_window),
        keep_running_in_background: behavior
            .keep_running_in_background
            .or(doc.keep_running_in_background)
            .unwrap_or(defaults.keep_running_in_background),
        start_minimized_with_windows: behavior
            .start_minimized_with_windows
            .or(doc.start_minimized_with_windows)
            .unwrap_or(defaults.start_minimized_with_windows),
        native_context_menu_default: behavior
            .native_context_menu_default
            .or(doc.native_context_menu_default)
            .unwrap_or(defaults.native_context_menu_default),
        restore_tabs_on_startup: behavior
            .restore_tabs_on_startup
            .or(doc.restore_tabs_on_startup)
            .unwrap_or(defaults.restore_tabs_on_startup),
        sync_gtk_bookmarks: behavior
            .sync_gtk_bookmarks
            .or(doc.sync_gtk_bookmarks)
            .unwrap_or(defaults.sync_gtk_bookmarks),
        terminal_command: tools
            .terminal_command
            .or(doc.terminal_command)
            .unwrap_or(defaults.terminal_command),
        editor_command: tools
            .editor_command
            .or(doc.editor_command)
            .unwrap_or(defaults.editor_command),
        quicklook_video_muted: tools
            .quicklook_video_muted
            .or(doc.quicklook_video_muted)
            .unwrap_or(defaults.quicklook_video_muted),
        quicklook_video_volume: tools
            .quicklook_video_volume
            .or(doc.quicklook_video_volume)
            .unwrap_or(defaults.quicklook_video_volume),
        colors: doc.colors.unwrap_or(defaults.colors),
        scripts: doc.scripts.unwrap_or(defaults.scripts),
        favorite_keys: parse_favorite_keys(doc.favorite_keys.unwrap_or_default())?,
    };
    settings.clamp_values();
    settings.normalize_favorite_keys();
    Ok(settings)
}

fn parse_favorite_keys(raw: BTreeMap<String, PathBuf>) -> Result<BTreeMap<char, PathBuf>, String> {
    raw.into_iter()
        .map(|(key, path)| {
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Ok((c, path)),
                _ => Err(format!(
                    "favorite_keys: key {key:?} must be a single character"
                )),
            }
        })
        .collect()
}

fn nonblank_string(value: String) -> Option<String> {
    (!value.trim().is_empty()).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sectioned_values_override_flat_keys_before_clamping() {
        let raw = r#"
theme = "files_light"
font_family = "Inter"
mono_font_family = "Mono"
font_size_px = 16
show_hidden_files = true
show_tabs = false
use_mft_service = false
terminal_command = "kitty"
quicklook_video_volume = 15

[appearance]
font_family = "  "
font_size = 250
[layout]
show_hidden_files = false
[behavior]
use_mft_service = true
[tools]
quicklook_video_volume = 200
"#;
        let settings = parse_config_toml(raw).unwrap();
        assert_eq!(settings.theme, ThemePreset::FilesLight);
        assert_eq!(settings.font_family, None);
        assert_eq!(settings.mono_font_family.as_deref(), Some("Mono"));
        assert_eq!(settings.font_size_px, 24);
        assert!(!settings.show_hidden_files);
        assert!(!settings.show_tabs);
        assert!(settings.use_mft_service);
        assert_eq!(settings.terminal_command, "kitty");
        assert_eq!(settings.quicklook_video_volume, 100);
        assert_eq!(settings.radius, AppSettings::default().radius);
    }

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
interface_size = "big"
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
        assert_eq!(s.interface_size, InterfaceSize::Big);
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

    #[test]
    fn pi_theme_and_accent_parse() {
        let s = parse_config_toml(
            "[appearance]\ntheme = \"pi_dark\"\naccent = \"pi_blue\"\nfont_family = \"DM Sans\"\n",
        )
        .unwrap();
        assert_eq!(s.theme, ThemePreset::PiDark);
        assert_eq!(s.accent, AccentPreset::PiBlue);
        assert_eq!(s.font_family.as_deref(), Some("DM Sans"));
        assert!(s.theme.resolves_dark(false));
    }
}
