//! Configuration paths, loading, and saving.

use super::AppSettings;
use crate::config_toml::{
    ConfigLoadResult, content_stamp, is_known_config_stamp, parse_config_toml, read_file_stamp,
    remember_config_stamp, render_settings_preserving_comments, render_starter_config_toml,
    resolve_effective_colors,
};
use std::path::{Path, PathBuf};

/// Writes `data` to `path` and flushes it to the disk, so a file renamed over another after this
/// is never found empty after a power loss.
pub(crate) fn write_synced(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::File::create(path)?;
    file.write_all(data)?;
    file.sync_all()
}

impl AppSettings {
    /// Returns `$XDG_CONFIG_HOME/file-manager` (`~/.config/file-manager`). Panics when neither
    /// `XDG_CONFIG_HOME` nor `HOME` is set: settings written to the working folder instead would
    /// be lost to the next start from another folder.
    pub fn config_dir() -> PathBuf {
        dirs::config_dir()
            .expect("no config folder: set HOME or XDG_CONFIG_HOME")
            .join("file-manager")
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

    /// Ensures `<config_dir>/config.toml` exists on disk (writing the commented starter template
    /// if missing) so users can open and edit it immediately.
    pub fn ensure_config_file_exists(&self) -> Result<PathBuf, String> {
        let dir = Self::config_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed to create config directory: {e}"))?;
        let path = Self::config_path();
        if !path.exists() {
            // Written aside and linked into place, so a crash never leaves half a config, and
            // a config another instance wrote meanwhile is kept.
            let tmp_path = dir.join(format!("config.toml.{}.tmp", std::process::id()));
            let starter = render_starter_config_toml(self);
            let linked = write_synced(&tmp_path, starter.as_bytes())
                .and_then(|()| std::fs::hard_link(&tmp_path, &path));
            if let Err(err) = std::fs::remove_file(&tmp_path)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!("file-manager: cannot remove {}: {err}", tmp_path.display());
            }
            match linked {
                Ok(()) => remember_config_stamp(Some(content_stamp(starter.as_bytes()))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("Failed to write starter config.toml: {e}")),
            }
        }
        Ok(path)
    }

    /// Loads `config.toml` + optional `theme_file` with full diagnostics (never silently clobbering
    /// user syntax errors).
    pub fn load_with_diagnostics() -> ConfigLoadResult {
        let toml_path = Self::config_path();
        match std::fs::read_to_string(&toml_path) {
            Ok(raw) => {
                let mut result = load_config_text(&raw, &Self::config_dir());
                result.stamp = Some(content_stamp(raw.as_bytes()));
                result
            }
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => default_diagnostics(
                Self::default(),
                Some(format!("config.toml: cannot read: {err}")),
            ),
            Err(_) => {
                // Fresh install: create starter commented `config.toml` so Linux/Arch users find
                // it right away.
                let defaults = Self::default();
                let error = defaults.ensure_config_file_exists().err();
                let mut result = default_diagnostics(defaults, error);
                result.stamp = read_file_stamp(&toml_path);
                result
            }
        }
    }

    /// Loads persisted settings from `config.toml` (or defaults).
    pub fn load() -> Self {
        Self::load_with_diagnostics().settings
    }

    /// Whether `config.toml` holds an edit File Manager has not loaded yet (written by hand, or
    /// by another program, and the reload has not run): a save would write the settings in
    /// memory over it.
    pub fn config_changed_outside() -> bool {
        let stamp = read_file_stamp(&Self::config_path());
        stamp.is_some() && !is_known_config_stamp(stamp)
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

        // One per process: two instances saving at once must not write into one temp file.
        let tmp_path = dir.join(format!("config.toml.{}.tmp", std::process::id()));
        write_synced(&tmp_path, toml_text.as_bytes())
            .and_then(|()| std::fs::rename(&tmp_path, &path))
            .map_err(|e| format!("Failed to write config.toml: {e}"))?;
        // What we wrote, not what is on disk now: an edit landing just after is not ours.
        remember_config_stamp(Some(content_stamp(toml_text.as_bytes())));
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

/// The settings in config.toml text `raw` with the theme file in `dir`; defaults when it does not
/// parse. Notices about dropped or changed values come before any theme error.
fn load_config_text(raw: &str, dir: &Path) -> ConfigLoadResult {
    let parsed = match parse_config_toml(raw) {
        Ok(parsed) => parsed,
        Err(err) => {
            return default_diagnostics(
                AppSettings::default(),
                Some(format!("config.toml: {err}")),
            );
        }
    };
    let mut result = load_theme_diagnostics(parsed.settings, dir);
    if let Some(notice) = parsed.notice {
        // Not "config.toml: …": that prefix marks a file that did not parse.
        let notice = format!("Config: {notice}");
        result.error = Some(match result.error {
            Some(theme_error) => format!("{notice}; {theme_error}"),
            None => notice,
        });
    }
    result
}

fn load_theme_diagnostics(settings: AppSettings, dir: &Path) -> ConfigLoadResult {
    let (effective_colors, theme_mode_override, theme_name, resolved_theme_path, error) =
        resolve_effective_colors(&settings, dir);
    ConfigLoadResult {
        settings,
        effective_colors,
        theme_mode_override,
        theme_name,
        resolved_theme_path,
        error,
        stamp: None,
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
        stamp: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_never_overwrites_a_config_that_does_not_parse() {
        let broken = "[appearance]\nfont_size_px = 18\ngrid_item_size = \"big\"\n";
        let err = render_config_update(Some(broken), &AppSettings::default()).unwrap_err();
        assert!(err.contains("grid_item_size"), "{err}");

        let valid = "[appearance]\nfont_size_px = 18\n";
        let settings = AppSettings {
            show_sidebar: false,
            ..parse_config_toml(valid).unwrap().settings
        };
        let text = render_config_update(Some(valid), &settings).unwrap();
        let reparsed = parse_config_toml(&text).unwrap().settings;
        assert_eq!(reparsed.font_size_px, 18);
        assert!(!reparsed.show_sidebar);
    }
}
