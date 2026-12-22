//! Deserialize and apply the sectioned TOML configuration.

use super::{ColorOverrides, GroupBy};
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
    favorite_keys: BTreeMap<String, PathBuf>,
    keybindings: BTreeMap<String, Vec<String>>,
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
    #[serde(alias = "font_size", deserialize_with = "saturating_u8")]
    font_size_px: Option<u8>,
    #[serde(alias = "mono_font_size", deserialize_with = "saturating_u8")]
    mono_font_size_px: Option<u8>,
    reduce_motion: Option<bool>,
    interface_size: Option<InterfaceSize>,
    #[serde(deserialize_with = "saturating_u16")]
    grid_item_size: Option<u16>,
    #[serde(deserialize_with = "saturating_u8")]
    radius: Option<u8>,
    #[serde(deserialize_with = "saturating_u8")]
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
    show_hidden_files: Option<bool>,
    show_file_extensions: Option<bool>,
    show_sidebar: Option<bool>,
    sidebar_section_order: Option<Vec<String>>,
    hidden_sidebar_sections: Option<Vec<String>>,
    collapsed_sidebar_sections: Option<Vec<String>>,
    quick_access_order: Option<Vec<String>>,
    hidden_quick_access: Option<Vec<String>>,
    pinned_folders: Option<Vec<PathBuf>>,
    #[serde(deserialize_with = "saturating_u16")]
    details_col_name: Option<u16>,
    #[serde(deserialize_with = "saturating_u16")]
    details_col_modified: Option<u16>,
    #[serde(deserialize_with = "saturating_u16")]
    details_col_type: Option<u16>,
    #[serde(deserialize_with = "saturating_u16")]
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
    #[serde(deserialize_with = "saturating_u8")]
    quicklook_video_volume: Option<u8>,
}

/// A whole number for a `u8` setting, saturated into `u8` (300 → 255, -1 → 0) so that
/// [`AppSettings::clamp_values`] brings it into the setting's range and names it, like a
/// value inside `u8` but out of range, instead of the whole file being rejected.
fn saturating_u8<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    let value = i64::deserialize(d)?.clamp(0, u8::MAX.into());
    Ok(Some(u8::try_from(value).expect("clamped into u8")))
}

/// [`saturating_u8`] for a `u16` setting.
fn saturating_u16<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u16>, D::Error> {
    let value = i64::deserialize(d)?.clamp(0, u16::MAX.into());
    Ok(Some(u16::try_from(value).expect("clamped into u16")))
}

/// A parsed `config.toml`.
#[derive(Debug)]
pub struct ParsedConfig {
    pub settings: AppSettings,
    /// Values left out without rejecting the file, e.g. a sidebar section that no longer exists.
    pub notice: Option<String>,
}

/// Parses a `config.toml` string into a clamped `AppSettings`; unknown keys are an error.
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
    let mut ignored = IgnoredNames::default();
    let mut settings = AppSettings {
        colors: doc.colors,
        favorite_keys: parse_favorite_keys(doc.favorite_keys)?,
        keybindings: doc.keybindings,
        ..AppSettings::default()
    };
    apply_appearance(&mut settings, doc.appearance);
    apply_layout(&mut settings, doc.layout, &mut ignored);
    apply_behavior(&mut settings, doc.behavior);
    apply_tools(&mut settings, doc.tools);
    let clamped = settings.clamp_values();
    let unpinned_keys = settings.normalize_favorite_keys();
    let notice = config_notice(&clamped, ignored, &unpinned_keys);
    Ok(ParsedConfig { settings, notice })
}

/// Sidebar section and Quick Access folder names in the config that no longer exist.
#[derive(Default)]
struct IgnoredNames {
    sections: Vec<String>,
    folders: Vec<String>,
    /// `pinned_folders` entries listed again after their first place.
    repeated_pins: Vec<String>,
}

/// Replaces `field` with `value` when the config sets it.
fn set<T>(field: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *field = value;
    }
}

fn apply_appearance(s: &mut AppSettings, a: TomlAppearance) {
    set(&mut s.theme, a.theme);
    set(&mut s.accent, a.accent);
    set(&mut s.theme_file, a.theme_file.map(nonblank_string));
    set(&mut s.icon_style, a.icon_style);
    set(&mut s.icon_theme, a.icon_theme);
    set(&mut s.font_family, a.font_family.map(nonblank_string));
    set(
        &mut s.mono_font_family,
        a.mono_font_family.map(nonblank_string),
    );
    set(&mut s.font_size_px, a.font_size_px);
    set(&mut s.mono_font_size_px, a.mono_font_size_px);
    set(&mut s.reduce_motion, a.reduce_motion);
    set(&mut s.interface_size, a.interface_size);
    set(&mut s.grid_item_size, a.grid_item_size);
    set(&mut s.radius, a.radius);
    set(&mut s.row_radius, a.row_radius);
}

fn apply_layout(s: &mut AppSettings, mut l: TomlLayout, ignored: &mut IgnoredNames) {
    apply_sidebar_lists(s, &mut l, ignored);
    set(&mut s.size_unit, l.size_unit);
    set(&mut s.default_view_mode, l.default_view_mode);
    set(&mut s.default_group_by, l.default_group_by);
    set(&mut s.show_hidden_files, l.show_hidden_files);
    set(&mut s.show_file_extensions, l.show_file_extensions);
    set(&mut s.show_sidebar, l.show_sidebar);
    set(&mut s.details_col_name, l.details_col_name);
    set(&mut s.details_col_modified, l.details_col_modified);
    set(&mut s.details_col_type, l.details_col_type);
    set(&mut s.details_col_size, l.details_col_size);
}

/// The sidebar's section and Quick Access lists (unknown names go to `ignored`) and the pinned
/// folders (repeats go to `ignored`).
fn apply_sidebar_lists(s: &mut AppSettings, l: &mut TomlLayout, ignored: &mut IgnoredNames) {
    let sections = &mut ignored.sections;
    let folders = &mut ignored.folders;
    set(
        &mut s.sidebar_section_order,
        l.sidebar_section_order
            .take()
            .map(|n| known_names(n, sections)),
    );
    set(
        &mut s.hidden_sidebar_sections,
        l.hidden_sidebar_sections
            .take()
            .map(|n| known_names(n, sections)),
    );
    set(
        &mut s.collapsed_sidebar_sections,
        l.collapsed_sidebar_sections
            .take()
            .map(|n| known_names(n, sections)),
    );
    set(
        &mut s.quick_access_order,
        l.quick_access_order.take().map(|n| known_names(n, folders)),
    );
    set(
        &mut s.hidden_quick_access,
        l.hidden_quick_access
            .take()
            .map(|n| known_names(n, folders)),
    );
    set(
        &mut s.pinned_folders,
        l.pinned_folders
            .take()
            .map(|pins| first_of_each(pins, &mut ignored.repeated_pins)),
    );
}

fn apply_behavior(s: &mut AppSettings, b: TomlBehavior) {
    set(&mut s.calculate_folder_sizes, b.calculate_folder_sizes);
    set(&mut s.restore_tabs_on_startup, b.restore_tabs_on_startup);
    set(&mut s.sync_gtk_bookmarks, b.sync_gtk_bookmarks);
}

fn apply_tools(s: &mut AppSettings, t: TomlTools) {
    set(&mut s.terminal_command, t.terminal_command);
    set(&mut s.editor_command, t.editor_command);
    set(&mut s.quicklook_video_muted, t.quicklook_video_muted);
    set(&mut s.quicklook_video_volume, t.quicklook_video_volume);
}

/// `pins` in order without repeats; each repeat is named in `repeated`. A folder pinned twice
/// would share one key, and moving or unpinning one copy would act on the other.
fn first_of_each(pins: Vec<PathBuf>, repeated: &mut Vec<String>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    pins.into_iter()
        .filter(|pin| {
            let first = seen.insert(pin.clone());
            if !first {
                repeated.push(pin.display().to_string());
            }
            first
        })
        .collect()
}

/// What the config set that was not used: values out of range (now clamped), unknown sidebar
/// sections and Quick Access folders, and favorite keys of folders that are not pinned.
fn config_notice(
    clamped: &[String],
    ignored: IgnoredNames,
    unpinned_keys: &[char],
) -> Option<String> {
    let mut notices = Vec::new();
    if !clamped.is_empty() {
        notices.push(format!("out of range, using {}", clamped.join(", ")));
    }
    for (mut names, what) in [
        (ignored.sections, "sidebar sections"),
        (ignored.folders, "Quick Access folders"),
    ] {
        names.dedup();
        if !names.is_empty() {
            notices.push(format!("ignored unknown {what}: {}", names.join(", ")));
        }
    }
    if !ignored.repeated_pins.is_empty() {
        notices.push(format!(
            "ignored repeated pinned_folders: {}",
            ignored.repeated_pins.join(", ")
        ));
    }
    if !unpinned_keys.is_empty() {
        let keys: Vec<String> = unpinned_keys.iter().map(char::to_string).collect();
        notices.push(format!(
            "ignored favorite_keys {} (their folders are not in pinned_folders)",
            keys.join(", ")
        ));
    }
    (!notices.is_empty()).then(|| notices.join("; "))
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

/// Keep the first occurrence of each section or folder so a single toggle
/// removes it. Report unknown names without rejecting the whole config.
fn known_names<T: serde::de::DeserializeOwned + Copy + Eq + std::hash::Hash>(
    names: Vec<String>,
    ignored: &mut Vec<String>,
) -> Vec<T> {
    use serde::de::IntoDeserializer;
    let mut seen = std::collections::HashSet::new();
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
        .filter(|v| seen.insert(*v))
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
show_tabs = false
show_sidbar = false
[colors]
acent = "#ffffff"
[tools]
terminal_comand = "kitty"
"##;
        let err = parse_config_toml(raw).unwrap_err();
        let unknown = err.strip_prefix("unknown keys: ").unwrap();
        for key in [
            "show_tabs",
            "layout.show_tabs",
            "layout.show_sidbar",
            "colors.acent",
            "tools.terminal_comand",
        ] {
            assert!(
                unknown.split(", ").any(|name| name == key),
                "{key} missing from {err}"
            );
        }
    }

    #[test]
    fn parses_sectioned_config_toml_with_colors() {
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
    }

    #[test]
    fn one_toggle_reverses_repeated_sidebar_settings() {
        let mut s = parse_config_toml(
            r#"[layout]
            hidden_sidebar_sections = ["pinned", "quick_access", "pinned"]
            collapsed_sidebar_sections = ["drives", "drives"]
            hidden_quick_access = ["downloads", "music", "downloads"]"#,
        )
        .unwrap()
        .settings;
        s.toggle_sidebar_section_visible(SidebarSection::Pinned);
        s.toggle_sidebar_section_collapsed(SidebarSection::Drives);
        s.toggle_quick_access(KnownFolderKind::Downloads);
        assert!(s.is_sidebar_section_visible(SidebarSection::Pinned));
        assert!(!s.is_sidebar_section_visible(SidebarSection::QuickAccess));
        assert!(!s.is_sidebar_section_collapsed(SidebarSection::Drives));
        assert!(s.is_quick_access_visible(KnownFolderKind::Downloads));
        assert!(!s.is_quick_access_visible(KnownFolderKind::Music));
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

    /// A number too big or negative for its setting's integer type is clamped like any
    /// other out-of-range value; the rest of the file still applies.
    #[test]
    fn a_value_beyond_its_integer_type_is_clamped_not_a_rejected_file() {
        let parsed = parse_config_toml(
            "[appearance]\ntheme = \"files_dark\"\nfont_size_px = 300\nradius = -1\n\
             grid_item_size = 70000\n[tools]\nquicklook_video_volume = 256\n",
        )
        .unwrap();
        let s = &parsed.settings;
        assert_eq!(s.theme, ThemePreset::FilesDark);
        assert_eq!((s.font_size_px, s.radius, s.grid_item_size), (24, 0, 180));
        assert_eq!(s.quicklook_video_volume, 100);
        let notice = parsed.notice.unwrap();
        assert!(notice.contains("font_size_px 255 → 24"), "{notice}");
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

    /// A folder listed twice in pinned_folders is pinned once, and the notice names it.
    #[test]
    fn a_repeated_pinned_folder_is_pinned_once() {
        let parsed =
            parse_config_toml("[layout]\npinned_folders = [\"/srv/a\", \"/srv/b\", \"/srv/a\"]\n")
                .unwrap();
        let pins: Vec<&str> = parsed
            .settings
            .pinned_folders
            .iter()
            .map(|p| p.to_str().unwrap())
            .collect();
        assert_eq!(pins, ["/srv/a", "/srv/b"]);
        assert_eq!(
            parsed.notice.as_deref(),
            Some("ignored repeated pinned_folders: /srv/a")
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

    #[test]
    fn accent_keys_default_to_system_and_keep_existing_aliases() {
        let default = parse_config_toml("[appearance]\ntheme = \"files_dark\"\n")
            .unwrap()
            .settings;
        assert_eq!(default.accent, AccentPreset::System);

        for (key, expected) in [
            ("system", AccentPreset::System),
            ("pi_blue", AccentPreset::PiBlue),
            ("blue", AccentPreset::FilesBlue),
            ("files_blue", AccentPreset::FilesBlue),
            ("files_cobalt", AccentPreset::FilesCobalt),
            ("cobalt", AccentPreset::FilesCobalt),
            ("files_teal", AccentPreset::FilesTeal),
            ("teal", AccentPreset::FilesTeal),
            ("mint", AccentPreset::FilesTeal),
            ("emerald", AccentPreset::Emerald),
            ("violet", AccentPreset::Violet),
            ("purple", AccentPreset::Violet),
            ("monochrome", AccentPreset::Monochrome),
            ("mono", AccentPreset::Monochrome),
        ] {
            let raw = format!("[appearance]\naccent = \"{key}\"\n");
            let parsed = parse_config_toml(&raw).unwrap().settings;
            assert_eq!(parsed.accent, expected, "accent key {key:?}");
        }
    }
}
