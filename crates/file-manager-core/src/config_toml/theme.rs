//! Hex color overrides and external theme file resolution.

use crate::settings::AppSettings;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::{Path, PathBuf};

/// Parses a `#RRGGBB`, `RRGGBB`, `0xRRGGBB`, or `#RGB` hex color into `0x00RRGGBB`.
pub fn parse_hex_color(input: &str) -> Result<u32, String> {
    let trimmed = input.trim();
    let hex = trimmed
        .strip_prefix('#')
        .or_else(|| trimmed.strip_prefix("0x"))
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);

    if hex.len() == 3 {
        let mut expanded = String::with_capacity(6);
        for ch in hex.chars() {
            expanded.push(ch);
            expanded.push(ch);
        }
        return u32::from_str_radix(&expanded, 16)
            .map_err(|_| format!("Invalid hex color \"{input}\""));
    }

    if hex.len() == 6 {
        return u32::from_str_radix(hex, 16).map_err(|_| format!("Invalid hex color \"{input}\""));
    }

    Err(format!(
        "Invalid hex color \"{input}\" (expected #RRGGBB or #RGB)"
    ))
}

/// Formats a `0x00RRGGBB` color as `#rrggbb`.
pub fn format_hex_color(color: u32) -> String {
    format!("#{:06x}", color & 0x00ff_ffff)
}

mod opt_hex_color {
    use super::*;
    use serde::de::{self, Visitor};

    pub fn serialize<S: Serializer>(val: &Option<u32>, s: S) -> Result<S::Ok, S::Error> {
        match val {
            Some(c) => s.serialize_str(&format_hex_color(*c)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
        struct HexVisitor;
        impl<'de> Visitor<'de> for HexVisitor {
            type Value = Option<u32>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a hex color string like \"#1e1e2e\" or integer")
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(None)
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(None)
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                if v.trim().is_empty() {
                    return Ok(None);
                }
                parse_hex_color(v).map(Some).map_err(E::custom)
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                rgb_from_integer(i128::from(v)).map(Some).map_err(E::custom)
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                rgb_from_integer(i128::from(v)).map(Some).map_err(E::custom)
            }
        }
        d.deserialize_any(HexVisitor)
    }
}

/// An integer color (`0x1e1e2e` in TOML) as RGB: 0 to 0xffffff; anything else is rejected,
/// as an invalid hex string is, instead of being cut to 24 bits.
fn rgb_from_integer(value: i128) -> Result<u32, String> {
    u32::try_from(value)
        .ok()
        .filter(|rgb| *rgb <= 0x00ff_ffff)
        .ok_or_else(|| format!("color {value} is not between 0 and 0xffffff"))
}

/// Optional hex color overrides for every surface, border, text, accent, status, media,
/// and syntax-highlighting token in File Manager's `Palette`.
/// Any `None` token inherits from `theme_file` or the active `theme` + `accent` preset.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorOverrides {
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub bg_base: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub bg_surface: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub bg_elevated: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub bg_hover: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub border_subtle: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub border: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub resize_hover: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub text_primary: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub text_secondary: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub text_muted: Option<u32>,
    #[serde(
        alias = "accent_primary",
        with = "opt_hex_color",
        skip_serializing_if = "Option::is_none"
    )]
    pub accent: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub accent_hover: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub accent_active: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub accent_fg: Option<u32>,
    #[serde(
        alias = "success",
        with = "opt_hex_color",
        skip_serializing_if = "Option::is_none"
    )]
    pub status_success: Option<u32>,
    #[serde(
        alias = "warning",
        with = "opt_hex_color",
        skip_serializing_if = "Option::is_none"
    )]
    pub status_warning: Option<u32>,
    #[serde(
        alias = "error",
        with = "opt_hex_color",
        skip_serializing_if = "Option::is_none"
    )]
    pub status_error: Option<u32>,
    #[serde(
        alias = "info",
        with = "opt_hex_color",
        skip_serializing_if = "Option::is_none"
    )]
    pub status_info: Option<u32>,
    #[serde(
        alias = "violet",
        with = "opt_hex_color",
        skip_serializing_if = "Option::is_none"
    )]
    pub status_violet: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub media_video: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub media_audio: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub syntax_keyword: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub syntax_string: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub syntax_comment: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub syntax_type: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub syntax_number: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub danger_hover: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub danger_active: Option<u32>,
    #[serde(with = "opt_hex_color", skip_serializing_if = "Option::is_none")]
    pub danger_fg: Option<u32>,
}

impl ColorOverrides {
    /// Merges `self` on top of `base` (any `Some` field in `self` overrides `base`).
    pub fn merge_over(&self, base: &Self) -> Self {
        Self {
            bg_base: self.bg_base.or(base.bg_base),
            bg_surface: self.bg_surface.or(base.bg_surface),
            bg_elevated: self.bg_elevated.or(base.bg_elevated),
            bg_hover: self.bg_hover.or(base.bg_hover),
            border_subtle: self.border_subtle.or(base.border_subtle),
            border: self.border.or(base.border),
            resize_hover: self.resize_hover.or(base.resize_hover),
            text_primary: self.text_primary.or(base.text_primary),
            text_secondary: self.text_secondary.or(base.text_secondary),
            text_muted: self.text_muted.or(base.text_muted),
            accent: self.accent.or(base.accent),
            accent_hover: self.accent_hover.or(base.accent_hover),
            accent_active: self.accent_active.or(base.accent_active),
            accent_fg: self.accent_fg.or(base.accent_fg),
            status_success: self.status_success.or(base.status_success),
            status_warning: self.status_warning.or(base.status_warning),
            status_error: self.status_error.or(base.status_error),
            status_info: self.status_info.or(base.status_info),
            status_violet: self.status_violet.or(base.status_violet),
            media_video: self.media_video.or(base.media_video),
            media_audio: self.media_audio.or(base.media_audio),
            syntax_keyword: self.syntax_keyword.or(base.syntax_keyword),
            syntax_string: self.syntax_string.or(base.syntax_string),
            syntax_comment: self.syntax_comment.or(base.syntax_comment),
            syntax_type: self.syntax_type.or(base.syntax_type),
            syntax_number: self.syntax_number.or(base.syntax_number),
            danger_hover: self.danger_hover.or(base.danger_hover),
            danger_active: self.danger_active.or(base.danger_active),
            danger_fg: self.danger_fg.or(base.danger_fg),
        }
    }

    /// Every token with its `[colors]` key, in config order.
    pub fn named(&self) -> [(&'static str, Option<u32>); 29] {
        [
            ("bg_base", self.bg_base),
            ("bg_surface", self.bg_surface),
            ("bg_elevated", self.bg_elevated),
            ("bg_hover", self.bg_hover),
            ("border_subtle", self.border_subtle),
            ("border", self.border),
            ("resize_hover", self.resize_hover),
            ("text_primary", self.text_primary),
            ("text_secondary", self.text_secondary),
            ("text_muted", self.text_muted),
            ("accent", self.accent),
            ("accent_hover", self.accent_hover),
            ("accent_active", self.accent_active),
            ("accent_fg", self.accent_fg),
            ("status_success", self.status_success),
            ("status_warning", self.status_warning),
            ("status_error", self.status_error),
            ("status_info", self.status_info),
            ("status_violet", self.status_violet),
            ("media_video", self.media_video),
            ("media_audio", self.media_audio),
            ("syntax_keyword", self.syntax_keyword),
            ("syntax_string", self.syntax_string),
            ("syntax_comment", self.syntax_comment),
            ("syntax_type", self.syntax_type),
            ("syntax_number", self.syntax_number),
            ("danger_hover", self.danger_hover),
            ("danger_active", self.danger_active),
            ("danger_fg", self.danger_fg),
        ]
    }

    pub fn active_count(&self) -> usize {
        self.named()
            .iter()
            .filter(|(_, value)| value.is_some())
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.active_count() == 0
    }
}

/// External TOML palette file referenced by `appearance.theme_file`.
/// Supports either a nested `[colors]` table or flat top-level color keys (ideal for pywal/matugen).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ThemeFile {
    pub name: Option<String>,
    pub mode: Option<String>,
    pub colors: ColorOverrides,
    /// Color keys at the top level, read by [`parse_theme_file`].
    #[serde(skip)]
    pub flat_colors: ColorOverrides,
}

/// Parses a theme file and names what it ignores: unknown keys, and a `mode` that is not
/// `dark` or `light`.
pub fn parse_theme_file(raw: &str) -> Result<(ThemeFile, Vec<String>), String> {
    fn parse<T: serde::de::DeserializeOwned>(raw: &str) -> Result<(T, Vec<String>), String> {
        let mut ignored = Vec::new();
        let value = serde_ignored::deserialize(toml::Deserializer::new(raw), |p| {
            ignored.push(p.to_string())
        })
        .map_err(|e| e.to_string())?;
        Ok((value, ignored))
    }
    let (mut theme, not_theme_keys) = parse::<ThemeFile>(raw)?;
    let (flat_colors, not_color_keys) = parse::<ColorOverrides>(raw)?;
    theme.flat_colors = flat_colors;
    // Top-level color keys are not theme fields and the theme fields are not colors: a key both
    // passes skip is unknown.
    let mut ignored: Vec<String> = not_theme_keys
        .into_iter()
        .filter(|key| key.starts_with("colors.") || not_color_keys.contains(key))
        .collect();
    if !ignored.is_empty() {
        ignored = vec![format!("unknown keys: {}", ignored.join(", "))];
    }
    if let Some(mode) = theme.mode.as_deref()
        && theme.resolved_is_dark().is_none()
    {
        ignored.push(format!("mode \"{mode}\" is not \"dark\" or \"light\""));
    }
    Ok((theme, ignored))
}

impl ThemeFile {
    pub fn resolved_colors(&self) -> ColorOverrides {
        self.colors.merge_over(&self.flat_colors)
    }

    pub fn resolved_is_dark(&self) -> Option<bool> {
        match self.mode.as_deref().map(str::trim) {
            Some(m) if m.eq_ignore_ascii_case("dark") => Some(true),
            Some(m) if m.eq_ignore_ascii_case("light") => Some(false),
            _ => None,
        }
    }
}

/// Expands a leading `~/` or `~\` against `dirs::home_dir()`.
pub fn expand_tilde(path: &str) -> PathBuf {
    let trimmed = path.trim();
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(trimmed)
}

/// Resolves `theme_file` relative to `config_dir` when it is not an absolute path.
pub fn resolve_theme_file_path(theme_file: &str, config_dir: &Path) -> Option<PathBuf> {
    let trimmed = theme_file.trim();
    if trimmed.is_empty() {
        return None;
    }
    let expanded = expand_tilde(trimmed);
    if expanded.is_absolute() {
        Some(expanded)
    } else {
        Some(config_dir.join(expanded))
    }
}

/// Loads an external theme TOML file and merges its palette under inline `[colors]`.
pub fn resolve_effective_colors(
    settings: &AppSettings,
    config_dir: &Path,
) -> (
    ColorOverrides,
    Option<bool>,
    Option<String>,
    Option<PathBuf>,
    Option<String>,
) {
    let Some(ref theme_file) = settings.theme_file else {
        return (settings.colors.clone(), None, None, None, None);
    };
    let Some(path) = resolve_theme_file_path(theme_file, config_dir) else {
        return (settings.colors.clone(), None, None, None, None);
    };
    match read_theme_file(&path) {
        Ok((tf, ignored)) => {
            let merged = settings.colors.merge_over(&tf.resolved_colors());
            let mode = tf.resolved_is_dark();
            let name = tf.name.or_else(|| {
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .map(ToOwned::to_owned)
            });
            let notice = (!ignored.is_empty())
                .then(|| format!("theme_file \"{}\": {}", path.display(), ignored.join("; ")));
            (merged, mode, name, Some(path), notice)
        }
        Err(err) => (settings.colors.clone(), None, None, Some(path), Some(err)),
    }
}

/// The theme file at `path`, with the keys it ignored; the error names the file.
fn read_theme_file(path: &Path) -> Result<(ThemeFile, Vec<String>), String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|err| format!("Failed to read theme_file \"{}\": {err}", path.display()))?;
    parse_theme_file(&raw)
        .map_err(|err| format!("Invalid theme_file \"{}\": {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_file_names_unknown_keys_and_a_bad_mode_and_keeps_the_rest() {
        let raw = "name = \"Wal\"\nmode = \"drak\"\nbg_base = \"#101010\"\nbg_bse = \"#000000\"\n\
                   [colors]\ntext_primary = \"#ff0000\"\nacent = \"#ffffff\"\n";
        let (theme, ignored) = parse_theme_file(raw).unwrap();
        assert_eq!(
            ignored,
            vec![
                "unknown keys: bg_bse, colors.acent".to_string(),
                "mode \"drak\" is not \"dark\" or \"light\"".to_string(),
            ]
        );
        let colors = theme.resolved_colors();
        assert_eq!(colors.bg_base, Some(0x101010));
        assert_eq!(colors.text_primary, Some(0xff0000));
        assert_eq!(theme.name.as_deref(), Some("Wal"));

        let (_, ignored) = parse_theme_file("mode = \"light\"\nbg_base = \"#101010\"\n").unwrap();
        assert!(ignored.is_empty(), "{ignored:?}");
    }

    /// An integer color must fit in RGB: -1 or 0x12345678 is an error naming the value, not
    /// white or a color cut to 24 bits.
    #[test]
    fn an_integer_color_out_of_rgb_range_is_rejected() {
        let (theme, _) = parse_theme_file("bg_base = 0x1e1e2e\nborder = 0\n").unwrap();
        let colors = theme.resolved_colors();
        assert_eq!(colors.bg_base, Some(0x1e1e2e));
        assert_eq!(colors.border, Some(0));
        let err = parse_theme_file("bg_base = -1\n").unwrap_err();
        assert!(
            err.contains("color -1 is not between 0 and 0xffffff"),
            "{err}"
        );
        let err = parse_theme_file("bg_base = 0x12345678\n").unwrap_err();
        assert!(err.contains("color 305419896 is not between"), "{err}");
    }

    #[test]
    fn parses_hex_colors_in_multiple_formats() {
        assert_eq!(parse_hex_color("#1e1e2e").unwrap(), 0x1e1e2e);
        assert_eq!(parse_hex_color("50C0FF").unwrap(), 0x50c0ff);
        assert_eq!(parse_hex_color("0x34d399").unwrap(), 0x34d399);
        assert_eq!(parse_hex_color("#abc").unwrap(), 0xaabbcc);
        assert!(parse_hex_color("not-a-color").is_err());
        assert_eq!(format_hex_color(0x50c0ff), "#50c0ff");
    }

    #[test]
    fn merges_external_theme_file_under_inline_colors() {
        let dir =
            std::env::temp_dir().join(format!("file-manager-theme-test-{}", uuid::Uuid::new_v4()));
        let themes = dir.join("themes");
        std::fs::create_dir_all(&themes).unwrap();
        std::fs::write(
            themes.join("mocha.toml"),
            "name = \"Catppuccin Mocha\"\nmode = \"dark\"\n[colors]\nbg_base = \"#1e1e2e\"\naccent = \"#89b4fa\"\n",
        )
        .unwrap();

        let settings = AppSettings {
            theme_file: Some("themes/mocha.toml".to_string()),
            colors: ColorOverrides {
                accent: Some(0xf5c2e7), // Inline override beats theme_file
                ..Default::default()
            },
            ..Default::default()
        };

        let (colors, mode, name, path, err) = resolve_effective_colors(&settings, &dir);
        assert!(err.is_none());
        assert_eq!(mode, Some(true));
        assert_eq!(name.as_deref(), Some("Catppuccin Mocha"));
        assert!(path.is_some());
        assert_eq!(colors.bg_base, Some(0x1e1e2e));
        assert_eq!(colors.accent, Some(0xf5c2e7));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_or_invalid_theme_file_keeps_inline_colors_and_names_the_file() {
        let dir =
            std::env::temp_dir().join(format!("file-manager-theme-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("bad.toml"), "[colors\n").unwrap();
        let inline = ColorOverrides {
            accent: Some(0xf5c2e7),
            ..Default::default()
        };
        for (file, message) in [
            ("gone.toml", "Failed to read theme_file"),
            ("bad.toml", "Invalid theme_file"),
        ] {
            let settings = AppSettings {
                theme_file: Some(file.to_string()),
                colors: inline.clone(),
                ..Default::default()
            };
            let (colors, mode, name, path, err) = resolve_effective_colors(&settings, &dir);
            assert_eq!(colors, inline);
            assert_eq!((mode, name), (None, None));
            assert_eq!(path, Some(dir.join(file)));
            let err = err.unwrap();
            assert!(err.starts_with(message), "{err}");
            assert!(err.contains(file), "{err}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
