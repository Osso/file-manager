//! Configuration paths, loading, saving, and legacy JSON migration.

use super::{AccentPreset, AppSettings};
use crate::config_toml::{
    ConfigLoadResult, parse_config_toml, read_file_stamp, remember_config_stamp,
    render_settings_preserving_comments, render_starter_config_toml, resolve_effective_colors,
};
use std::path::{Path, PathBuf};

impl AppSettings {
    /// Returns `$XDG_CONFIG_HOME/file-manager` (`~/.config/file-manager`).
    pub fn config_dir() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("file-manager")
    }

    /// Returns the path to `config.toml`.
    pub fn config_path() -> PathBuf {
        Self::config_dir().join("config.toml")
    }

    /// Returns the `<config_dir>/themes` directory for external TOML color palettes.
    pub fn themes_dir() -> PathBuf {
        Self::config_dir().join("themes")
    }

    /// Returns the `<config_dir>/scripts` directory for auto-discovered user context-menu scripts.
    pub fn scripts_dir() -> PathBuf {
        Self::config_dir().join("scripts")
    }

    /// Candidate legacy `settings.json` paths (including pre-v1.1 capitalized `~/.config/File Manager` on Linux).
    fn legacy_json_candidates() -> Vec<PathBuf> {
        let mut out = vec![Self::config_dir().join("settings.json")];
        if let Some(base) = dirs::config_dir() {
            out.push(base.join("File Manager").join("settings.json"));
        }
        out
    }

    /// Ensures `<config_dir>/config.toml` exists on disk (writing the commented starter template
    /// if missing) so users can open and edit it immediately.
    pub fn ensure_config_file_exists(&self) -> Result<PathBuf, String> {
        let dir = Self::config_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed to create config directory: {e}"))?;
        let path = Self::config_path();
        if !path.exists() {
            let content = render_starter_config_toml(self);
            std::fs::write(&path, content)
                .map_err(|e| format!("Failed to write starter config.toml: {e}"))?;
            remember_config_stamp(read_file_stamp(&path));
        }
        Ok(path)
    }

    /// Loads `config.toml` + optional `theme_file` with full diagnostics (never silently clobbering
    /// user syntax errors). Automatically migrates legacy `settings.json` once when `config.toml`
    /// does not exist yet.
    pub fn load_with_diagnostics() -> ConfigLoadResult {
        let dir = Self::config_dir();
        let toml_path = Self::config_path();

        if let Ok(raw) = std::fs::read_to_string(&toml_path) {
            return match parse_config_toml(&raw) {
                Ok(settings) => load_theme_diagnostics(settings, &dir, false),
                Err(err) => {
                    default_diagnostics(Self::default(), Some(format!("config.toml: {err}")))
                }
            };
        }

        if let Some(settings) = Self::migrate_and_save_legacy_json() {
            return load_theme_diagnostics(settings, &dir, true);
        }

        // Fresh install: create starter commented `config.toml` so Linux/Arch users find it right away.
        let defaults = Self::default();
        if let Err(err) = defaults.ensure_config_file_exists() {
            eprintln!("{err}");
        }
        default_diagnostics(defaults, None)
    }

    fn migrate_and_save_legacy_json() -> Option<Self> {
        for legacy_path in Self::legacy_json_candidates() {
            if let Ok(raw) = std::fs::read_to_string(&legacy_path) {
                let (mut settings, _) = Self::parse_legacy_json(&raw);
                settings.clamp_values();
                let _ = settings.save();
                return Some(settings);
            }
        }
        None
    }

    /// Loads persisted settings from `config.toml` (falling back to legacy `settings.json` or defaults).
    pub fn load() -> Self {
        Self::load_with_diagnostics().settings
    }

    fn parse_legacy_json(raw: &str) -> (Self, bool) {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
            return (Self::default(), false);
        };
        let is_legacy_pre_theme = val.get("theme").is_none();
        let Ok(mut parsed) = serde_json::from_value::<Self>(val) else {
            return (Self::default(), false);
        };
        if is_legacy_pre_theme && parsed.accent == AccentPreset::Emerald {
            parsed.accent = AccentPreset::FilesBlue;
            return (parsed, true);
        }
        (parsed, false)
    }

    /// Saves settings to `config.toml` while preserving any user comments and hand-written layout.
    pub fn save(&self) -> Result<(), String> {
        let dir = Self::config_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed to create settings directory: {e}"))?;
        let path = Self::config_path();
        // An unreadable config must not be replaced by a fresh render that loses its comments.
        let existing = match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("Failed to read config.toml before saving: {e}")),
        };
        let toml_text = render_config_update(existing.as_deref(), self)?;

        let tmp_path = dir.join("config.toml.tmp");
        std::fs::write(&tmp_path, &toml_text)
            .and_then(|()| std::fs::rename(&tmp_path, &path))
            .map_err(|e| format!("Failed to write config.toml: {e}"))?;
        remember_config_stamp(read_file_stamp(&path));
        Ok(())
    }
}

/// Renders the new `config.toml` text. A config that does not parse ran on defaults, so writing
/// over it would replace the user's values with those defaults.
fn render_config_update(existing: Option<&str>, settings: &AppSettings) -> Result<String, String> {
    if let Some(text) = existing {
        parse_config_toml(text).map_err(|e| format!("Not saving: fix config.toml first ({e})"))?;
    }
    Ok(render_settings_preserving_comments(existing, settings))
}

fn load_theme_diagnostics(
    settings: AppSettings,
    dir: &Path,
    migrated_from_json: bool,
) -> ConfigLoadResult {
    let (effective_colors, theme_mode_override, theme_name, resolved_theme_path, error) =
        resolve_effective_colors(&settings, dir);
    ConfigLoadResult {
        settings,
        effective_colors,
        theme_mode_override,
        theme_name,
        resolved_theme_path,
        error,
        migrated_from_json,
    }
}

fn default_diagnostics(settings: AppSettings, error: Option<String>) -> ConfigLoadResult {
    ConfigLoadResult {
        effective_colors: settings.colors.clone(),
        settings,
        theme_mode_override: None,
        theme_name: None,
        resolved_theme_path: None,
        error,
        migrated_from_json: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ThemePreset;

    #[test]
    fn saving_never_overwrites_a_config_that_does_not_parse() {
        let broken = "[appearance]\nfont_size_px = 18\ngrid_item_size = \"big\"\n";
        let err = render_config_update(Some(broken), &AppSettings::default()).unwrap_err();
        assert!(err.contains("grid_item_size"), "{err}");

        let valid = "[appearance]\nfont_size_px = 18\n";
        let settings = AppSettings {
            show_sidebar: false,
            ..parse_config_toml(valid).unwrap()
        };
        let text = render_config_update(Some(valid), &settings).unwrap();
        let reparsed = parse_config_toml(&text).unwrap();
        assert_eq!(reparsed.font_size_px, 18);
        assert!(!reparsed.show_sidebar);
    }

    #[test]
    fn migrates_legacy_emerald_default_to_files_blue_without_overwriting_explicit_choice() {
        let legacy_json = r#"{"accent":"Emerald","show_tabs":true}"#;
        let (migrated_settings, did_migrate) = AppSettings::parse_legacy_json(legacy_json);
        assert!(did_migrate);
        assert_eq!(migrated_settings.theme, ThemePreset::FilesSystem);
        assert_eq!(migrated_settings.accent, AccentPreset::FilesBlue);

        let explicit_json = r#"{"theme":"ObsidianDark","accent":"Emerald"}"#;
        let (explicit_settings, did_migrate_explicit) =
            AppSettings::parse_legacy_json(explicit_json);
        assert!(!did_migrate_explicit);
        assert_eq!(explicit_settings.theme, ThemePreset::ObsidianDark);
        assert_eq!(explicit_settings.accent, AccentPreset::Emerald);
    }
}
