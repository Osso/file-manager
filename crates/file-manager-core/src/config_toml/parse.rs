//! Deserialize and apply the sectioned TOML configuration.

use super::{ColorOverrides, CustomScript, GroupBy};
use crate::entry::ViewMode;
use crate::settings::{AccentPreset, AppSettings, IconStyle, InterfaceSize, SizeUnit, ThemePreset};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TomlConfigDocument {
    appearance: TomlAppearance,
    colors: ColorOverrides,
    layout: TomlLayout,
    behavior: TomlBehavior,
    tools: TomlTools,
    scripts: Vec<CustomScript>,
    favorite_keys: BTreeMap<String, PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TomlAppearance {
    theme: Option<ThemePreset>,
    accent: Option<AccentPreset>,
    theme_file: Option<String>,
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
    show_hidden_files: Option<bool>,
    show_file_extensions: Option<bool>,
    show_sidebar: Option<bool>,
    sidebar_section_order: Option<Vec<String>>,
    hidden_sidebar_sections: Option<Vec<String>>,
    collapsed_sidebar_sections: Option<Vec<String>>,
    quick_access_order: Option<Vec<String>>,
    hidden_quick_access: Option<Vec<String>>,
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

/// Parses a `config.toml` string into a clamped `AppSettings`; unknown keys are an error.
/// A parsed `config.toml`.
#[derive(Debug)]
pub struct ParsedConfig {
    pub settings: AppSettings,
    /// Values left out without rejecting the file, e.g. a sidebar section that no longer exists.
    pub notice: Option<String>,
}

pub fn parse_config_toml(raw: &str) -> Result<ParsedConfig, String> {
    let mut unknown_keys = Vec::new();
    let doc: TomlConfigDocument =
        serde_ignored::deserialize(toml::Deserializer::new(raw), |path| {
            unknown_keys.push(path.to_string());
        })
        .map_err(|e| format!("TOML syntax error: {e}"))?;
    if !unknown_keys.is_empty() {
        return Err(format!("unknown keys: {}", unknown_keys.join(", ")));
    }
    let defaults = AppSettings::default();
    let mut ignored_sections = Vec::new();
    let mut ignored_folders = Vec::new();
    let TomlConfigDocument {
        appearance,
        layout,
        behavior,
        tools,
        colors,
        scripts,
        favorite_keys,
    } = doc;
    let mut settings = AppSettings {
        theme: appearance.theme.unwrap_or(defaults.theme),
        accent: appearance.accent.unwrap_or(defaults.accent),
        theme_file: appearance
            .theme_file
            .map(nonblank_string)
            .unwrap_or(defaults.theme_file),
        icon_style: appearance.icon_style.unwrap_or(defaults.icon_style),
        icon_theme: appearance.icon_theme.unwrap_or(defaults.icon_theme),
        font_family: appearance
            .font_family
            .map(nonblank_string)
            .unwrap_or(defaults.font_family),
        mono_font_family: appearance
            .mono_font_family
            .map(nonblank_string)
            .unwrap_or(defaults.mono_font_family),
        font_size_px: appearance.font_size_px.unwrap_or(defaults.font_size_px),
        mono_font_size_px: appearance
            .mono_font_size_px
            .unwrap_or(defaults.mono_font_size_px),
        interface_size: appearance.interface_size.unwrap_or(defaults.interface_size),
        grid_item_size: appearance.grid_item_size.unwrap_or(defaults.grid_item_size),
        radius: appearance.radius.unwrap_or(defaults.radius),
        row_radius: appearance.row_radius.unwrap_or(defaults.row_radius),
        size_unit: layout.size_unit.unwrap_or(defaults.size_unit),
        default_view_mode: layout
            .default_view_mode
            .unwrap_or(defaults.default_view_mode),
        default_group_by: layout.default_group_by.unwrap_or(defaults.default_group_by),
        show_tabs: layout.show_tabs.unwrap_or(defaults.show_tabs),
        show_hidden_files: layout
            .show_hidden_files
            .unwrap_or(defaults.show_hidden_files),
        show_file_extensions: layout
            .show_file_extensions
            .unwrap_or(defaults.show_file_extensions),
        show_sidebar: layout.show_sidebar.unwrap_or(defaults.show_sidebar),
        sidebar_section_order: layout
            .sidebar_section_order
            .map(|names| known_names(names, &mut ignored_sections))
            .unwrap_or(defaults.sidebar_section_order),
        hidden_sidebar_sections: layout
            .hidden_sidebar_sections
            .map(|names| known_names(names, &mut ignored_sections))
            .unwrap_or(defaults.hidden_sidebar_sections),
        collapsed_sidebar_sections: layout
            .collapsed_sidebar_sections
            .map(|names| known_names(names, &mut ignored_sections))
            .unwrap_or(defaults.collapsed_sidebar_sections),
        quick_access_order: layout
            .quick_access_order
            .map(|names| known_names(names, &mut ignored_folders))
            .unwrap_or(defaults.quick_access_order),
        hidden_quick_access: layout
            .hidden_quick_access
            .map(|names| known_names(names, &mut ignored_folders))
            .unwrap_or(defaults.hidden_quick_access),
        pinned_folders: layout.pinned_folders.unwrap_or(defaults.pinned_folders),
        details_col_name: layout.details_col_name.unwrap_or(defaults.details_col_name),
        details_col_modified: layout
            .details_col_modified
            .unwrap_or(defaults.details_col_modified),
        details_col_type: layout.details_col_type.unwrap_or(defaults.details_col_type),
        details_col_size: layout.details_col_size.unwrap_or(defaults.details_col_size),
        calculate_folder_sizes: behavior
            .calculate_folder_sizes
            .unwrap_or(defaults.calculate_folder_sizes),
        restore_tabs_on_startup: behavior
            .restore_tabs_on_startup
            .unwrap_or(defaults.restore_tabs_on_startup),
        sync_gtk_bookmarks: behavior
            .sync_gtk_bookmarks
            .unwrap_or(defaults.sync_gtk_bookmarks),
        terminal_command: tools.terminal_command.unwrap_or(defaults.terminal_command),
        editor_command: tools.editor_command.unwrap_or(defaults.editor_command),
        quicklook_video_muted: tools
            .quicklook_video_muted
            .unwrap_or(defaults.quicklook_video_muted),
        quicklook_video_volume: tools
            .quicklook_video_volume
            .unwrap_or(defaults.quicklook_video_volume),
        colors,
        scripts,
        favorite_keys: parse_favorite_keys(favorite_keys)?,
    };
    let clamped = settings.clamp_values();
    let unpinned_keys = settings.normalize_favorite_keys();
    let mut notices = Vec::new();
    if !clamped.is_empty() {
        notices.push(format!("out of range, using {}", clamped.join(", ")));
    }
    for (mut ignored, what) in [
        (ignored_sections, "sidebar sections"),
        (ignored_folders, "Quick Access folders"),
    ] {
        ignored.dedup();
        if !ignored.is_empty() {
            notices.push(format!("ignored unknown {what}: {}", ignored.join(", ")));
        }
    }
    if !unpinned_keys.is_empty() {
        let keys: Vec<String> = unpinned_keys.iter().map(char::to_string).collect();
        notices.push(format!(
            "ignored favorite_keys {} (their folders are not in pinned_folders)",
            keys.join(", ")
        ));
    }
    let notice = (!notices.is_empty()).then(|| notices.join("; "));
    Ok(ParsedConfig { settings, notice })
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

/// The values named in `names` (sidebar sections, Quick Access folders); names that no longer
/// exist go to `ignored`, so a stale entry does not reject the whole config.
fn known_names<T: serde::de::DeserializeOwned>(
    names: Vec<String>,
    ignored: &mut Vec<String>,
) -> Vec<T> {
    use serde::de::IntoDeserializer;
    names
        .into_iter()
        .filter_map(|name| {
            let de: serde::de::value::StrDeserializer<'_, serde::de::value::Error> =
                name.as_str().into_deserializer();
            let value = T::deserialize(de).ok();
            if value.is_none() {
                ignored.push(name);
            }
            value
        })
        .collect()
}

fn nonblank_string(value: String) -> Option<String> {
    (!value.trim().is_empty()).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::KnownFolderKind;
    use crate::settings::SidebarSection;

    #[test]
    fn sectioned_values_are_clamped_and_blank_strings_unset() {
        let raw = r#"
[appearance]
font_family = "  "
mono_font_family = "Mono"
font_size = 250
[layout]
show_hidden_files = true
[tools]
quicklook_video_volume = 200
"#;
        let settings = parse_config_toml(raw).unwrap().settings;
        assert_eq!(settings.font_family, None);
        assert_eq!(settings.mono_font_family.as_deref(), Some("Mono"));
        assert_eq!(settings.font_size_px, 24);
        assert!(settings.show_hidden_files);
        assert_eq!(settings.quicklook_video_volume, 100);
        assert_eq!(settings.radius, AppSettings::default().radius);
    }

    #[test]
    fn unknown_keys_are_an_error() {
        let raw = r##"
show_tabs = false
[layout]
show_sidbar = false
[colors]
acent = "#ffffff"
[[scripts]]
name = "Echo"
command = "echo"
targt = "files"
"##;
        let err = parse_config_toml(raw).unwrap_err();
        for key in [
            "show_tabs",
            "layout.show_sidbar",
            "colors.acent",
            "scripts.0.targt",
        ] {
            assert!(err.contains(key), "{key} missing from {err}");
        }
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
        let s = parse_config_toml(raw).unwrap().settings;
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
    fn unknown_sidebar_sections_are_dropped_and_named() {
        let parsed = parse_config_toml(
            "[layout]\nsidebar_section_order = [\"drives\", \"linux_wsl\", \"pinned\"]\n",
        )
        .unwrap();
        assert_eq!(
            parsed.settings.sidebar_section_order,
            [SidebarSection::Drives, SidebarSection::Pinned]
        );
        assert_eq!(
            parsed.notice.as_deref(),
            Some("ignored unknown sidebar sections: linux_wsl")
        );
    }

    #[test]
    fn values_out_of_range_are_clamped_and_named() {
        let parsed =
            parse_config_toml("[appearance]\nfont_size_px = 40\ngrid_item_size = 120\n").unwrap();
        assert_eq!(parsed.settings.font_size_px, 24);
        assert_eq!(parsed.settings.grid_item_size, 120);
        assert_eq!(
            parsed.notice.as_deref(),
            Some("out of range, using font_size_px 40 → 24")
        );
    }

    #[test]
    fn unknown_quick_access_folders_are_dropped_and_named() {
        let parsed = parse_config_toml(
            "[layout]\nquick_access_order = [\"music\", \"templates\", \"desktop\"]\n\
             hidden_quick_access = [\"public\", \"Videos\"]\n",
        )
        .unwrap();
        assert_eq!(
            parsed.settings.quick_access_order,
            [KnownFolderKind::Music, KnownFolderKind::Desktop]
        );
        assert!(parsed.settings.hidden_quick_access.is_empty());
        assert_eq!(
            parsed.notice.as_deref(),
            Some("ignored unknown Quick Access folders: templates, public, Videos")
        );
    }

    #[test]
    fn a_favorite_key_for_an_unpinned_folder_is_dropped_and_named() {
        let parsed = parse_config_toml(
            "[layout]\npinned_folders = [\"/srv/a\"]\n[favorite_keys]\na = \"/srv/a\"\nz = \"/srv/gone\"\n",
        )
        .unwrap();
        assert_eq!(
            parsed.settings.favorite_for_key('a'),
            Some(std::path::Path::new("/srv/a"))
        );
        assert_eq!(parsed.settings.favorite_for_key('z'), None);
        assert_eq!(
            parsed.notice.as_deref(),
            Some("ignored favorite_keys z (their folders are not in pinned_folders)")
        );
    }

    #[test]
    fn pi_theme_and_accent_parse() {
        let s = parse_config_toml(
            "[appearance]\ntheme = \"pi_dark\"\naccent = \"pi_blue\"\nfont_family = \"DM Sans\"\n",
        )
        .unwrap()
        .settings;
        assert_eq!(s.theme, ThemePreset::PiDark);
        assert_eq!(s.accent, AccentPreset::PiBlue);
        assert_eq!(s.font_family.as_deref(), Some("DM Sans"));
        assert!(s.theme.resolves_dark(false));
    }
}
