//! Configuration paths, loading, saving, and legacy JSON migration.

use super::{AccentPreset, AppSettings};
use crate::config_toml::{
    ConfigLoadResult, note_self_save, parse_config_toml, render_settings_preserving_comments,
    render_starter_config_toml, resolve_effective_colors,
};
use std::path::PathBuf;

impl AppSettings {
    /// Returns the platform config directory path for File Manager:
    /// - Linux: `$XDG_CONFIG_HOME/file-manager` (`~/.config/file-manager`)
    /// - Windows / macOS: `%APPDATA%\File Manager` / `~/Library/Application Support/File Manager`
    pub fn config_dir() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        #[cfg(target_os = "linux")]
        {
            base.join("file-manager")
        }
        #[cfg(not(target_os = "linux"))]
        {
            base.join("File Manager")
        }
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
        #[cfg(target_os = "linux")]
        {
            let mut out = vec![Self::config_dir().join("settings.json")];
            if let Some(base) = dirs::config_dir() {
                out.push(base.join("File Manager").join("settings.json"));
            }
            out
        }
        #[cfg(not(target_os = "linux"))]
        {
            vec![Self::config_dir().join("settings.json")]
        }
    }

    /// Ensures `<config_dir>/config.toml` exists on disk (writing the commented starter template
    /// if missing) so users can open and edit it immediately.
    pub fn ensure_config_file_exists(&self) -> Result<PathBuf, String> {
        let dir = Self::config_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed to create config directory: {e}"))?;
        let path = Self::config_path();
        if !path.exists() {
            note_self_save();
            let content = render_starter_config_toml(self);
            std::fs::write(&path, content)
                .map_err(|e| format!("Failed to write starter config.toml: {e}"))?;
            note_self_save();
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
            match parse_config_toml(&raw) {
                Ok(settings) => {
                    let (
                        effective_colors,
                        theme_mode_override,
                        theme_name,
                        resolved_theme_path,
                        theme_err,
                    ) = resolve_effective_colors(&settings, &dir);
                    return ConfigLoadResult {
                        settings,
                        effective_colors,
                        theme_mode_override,
                        theme_name,
                        resolved_theme_path,
                        error: theme_err,
                        migrated_from_json: false,
                    };
                }
                Err(err) => {
                    let defaults = Self::default();
                    return ConfigLoadResult {
                        effective_colors: defaults.colors.clone(),
                        settings: defaults,
                        theme_mode_override: None,
                        theme_name: None,
                        resolved_theme_path: None,
                        error: Some(format!("config.toml: {err}")),
                        migrated_from_json: false,
                    };
                }
            }
        }

        // One-time migration from legacy `settings.json` (or `~/.config/File Manager/settings.json`).
        for legacy_path in Self::legacy_json_candidates() {
            if let Ok(raw) = std::fs::read_to_string(&legacy_path) {
                let (mut parsed, _) = Self::parse_with_migration(&raw);
                parsed.clamp_values();
                let _ = parsed.save();
                let (
                    effective_colors,
                    theme_mode_override,
                    theme_name,
                    resolved_theme_path,
                    theme_err,
                ) = resolve_effective_colors(&parsed, &dir);
                return ConfigLoadResult {
                    settings: parsed,
                    effective_colors,
                    theme_mode_override,
                    theme_name,
                    resolved_theme_path,
                    error: theme_err,
                    migrated_from_json: true,
                };
            }
        }

        // Fresh install: create starter commented `config.toml` so Linux/Arch users find it right away.
        let defaults = Self::default();
        let _ = defaults.ensure_config_file_exists();
        ConfigLoadResult {
            effective_colors: defaults.colors.clone(),
            settings: defaults,
            theme_mode_override: None,
            theme_name: None,
            resolved_theme_path: None,
            error: None,
            migrated_from_json: false,
        }
    }

    /// Loads persisted settings from `config.toml` (falling back to legacy `settings.json` or defaults).
    pub fn load() -> Self {
        Self::load_with_diagnostics().settings
    }

    fn parse_with_migration(raw: &str) -> (Self, bool) {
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
        let existing = std::fs::read_to_string(&path).ok();
        let toml_text = render_settings_preserving_comments(existing.as_deref(), self);

        note_self_save();
        let tmp_path = dir.join("config.toml.tmp");
        let write_result = std::fs::write(&tmp_path, &toml_text).and_then(|()| {
            std::fs::rename(&tmp_path, &path).or_else(|_| {
                let _ = std::fs::remove_file(&tmp_path);
                std::fs::write(&path, &toml_text)
            })
        });
        note_self_save();
        write_result.map_err(|e| format!("Failed to write config.toml: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ThemePreset;

    #[test]
    fn migrates_legacy_emerald_default_to_files_blue_without_overwriting_explicit_choice() {
        let legacy_json = r#"{"accent":"Emerald","show_tabs":true}"#;
        let (migrated_settings, did_migrate) = AppSettings::parse_with_migration(legacy_json);
        assert!(did_migrate);
        assert_eq!(migrated_settings.theme, ThemePreset::FilesSystem);
        assert_eq!(migrated_settings.accent, AccentPreset::FilesBlue);

        let explicit_json = r#"{"theme":"ObsidianDark","accent":"Emerald"}"#;
        let (explicit_settings, did_migrate_explicit) =
            AppSettings::parse_with_migration(explicit_json);
        assert!(!did_migrate_explicit);
        assert_eq!(explicit_settings.theme, ThemePreset::ObsidianDark);
        assert_eq!(explicit_settings.accent, AccentPreset::Emerald);
    }
}
