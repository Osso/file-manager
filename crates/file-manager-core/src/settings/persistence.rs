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
            remove_temp_file(&tmp_path);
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
        match load_config_file(&toml_path, &Self::config_dir()) {
            Ok(result) => result,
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

        write_config_file(&path, &toml_text)
            .map_err(|e| format!("Failed to write config.toml: {e}"))?;
        // What we wrote, not what is on disk now: an edit landing just after is not ours.
        remember_config_stamp(Some(content_stamp(toml_text.as_bytes())));
        Ok(())
    }
}

/// The settings in the config file at `path` (theme files in `dir`), stamped with the bytes
/// read: a file that is not UTF-8 text runs on defaults with that error, and its stamp is
/// still known, so it does not count as changed outside File Manager.
fn load_config_file(path: &Path, dir: &Path) -> std::io::Result<ConfigLoadResult> {
    let bytes = std::fs::read(path)?;
    let mut result = match std::str::from_utf8(&bytes) {
        Ok(raw) => load_config_text(raw, dir),
        Err(err) => default_diagnostics(
            AppSettings::default(),
            Some(format!("config.toml: not UTF-8 text ({err})")),
        ),
    };
    result.stamp = Some(content_stamp(&bytes));
    Ok(result)
}

/// Replaces the file at `path` with `text` through a synced temp file renamed over it. A
/// symlink (a config kept in a dotfiles repo) is written through to its target, even one
/// whose target is missing, and the file keeps its permissions. A failed write leaves no
/// temp file.
fn write_config_file(path: &Path, text: &str) -> std::io::Result<()> {
    let target = match std::fs::canonicalize(path) {
        Ok(target) => target,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => dangling_link_target(path)?,
        Err(e) => return Err(e),
    };
    let permissions = match std::fs::metadata(&target) {
        Ok(meta) => Some(meta.permissions()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let dir = target.parent().unwrap_or(Path::new("."));
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    // One per process: two instances saving at once must not write into one temp file.
    let tmp_path = dir.join(format!("{name}.{}.tmp", std::process::id()));
    let written = write_synced(&tmp_path, text.as_bytes())
        .and_then(|()| permissions.map_or(Ok(()), |p| std::fs::set_permissions(&tmp_path, p)))
        .and_then(|()| std::fs::rename(&tmp_path, &target));
    if written.is_err() {
        remove_temp_file(&tmp_path);
    }
    written
}

/// Removes the temp file of a write that failed part way; one never created is fine.
pub(crate) fn remove_temp_file(tmp_path: &Path) {
    if let Err(err) = std::fs::remove_file(tmp_path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("file-manager: cannot remove {}: {err}", tmp_path.display());
    }
}

/// Where a save to `path`, which does not resolve, goes: the missing file at the end of its
/// chain of symlinks (each relative to its link's folder), else `path` itself (no file yet).
fn dangling_link_target(path: &Path) -> std::io::Result<PathBuf> {
    // The kernel's own limit (ELOOP); canonicalize reports a loop before this runs.
    const MAX_LINKS: usize = 40;
    let mut path = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        match std::fs::read_link(&path) {
            Ok(target) => path = path.parent().unwrap_or(Path::new(".")).join(target),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidInput => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(path),
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other(format!(
        "more than {MAX_LINKS} symlinks to follow"
    )))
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
/// parse. Config notices (dropped or clamped values, in `notice`) stay separate from any
/// theme error in `error`, so a save that fixes the config clears the notice alone.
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
    result.notice = parsed.notice.map(|n| format!("Config: {n}"));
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
        notice: None,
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
        notice: None,
        error,
        stamp: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_keys_block_reload_but_a_missing_theme_does_not() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let obsolete = load_config_text("[appearance]\nwindow_backdrop = 'none'", &dir);
        assert_eq!(
            obsolete.config_file_error(),
            Some("config.toml: unknown keys: appearance.window_backdrop")
        );
        let themed = load_config_text(
            "[appearance]\ntheme_file = 'missing.toml'\nfont_size_px = 19",
            &dir,
        );
        assert!(themed.error.as_deref().unwrap().contains("missing.toml"));
        assert_eq!(themed.config_file_error(), None);
        assert_eq!(themed.settings.font_size_px, 19);
    }

    /// A clamped value is a notice, not an error: saving the loaded (already clamped)
    /// settings writes the fixed value, so reloading the rendered text has no notice,
    /// while a missing-theme error in the same config is still reported on its own.
    #[test]
    fn a_clamped_notice_clears_on_save_reload_but_the_theme_error_survives() {
        let dir = std::env::temp_dir().join(format!("fm-config-notice-{}", uuid::Uuid::new_v4()));
        let raw = "[appearance]\ngrid_item_size = 400\ntheme_file = 'missing-theme.toml'\n";
        let before = load_config_text(raw, &dir);
        assert_eq!(before.settings.grid_item_size, 180);
        assert_eq!(
            before.notice.as_deref(),
            Some("Config: out of range, using grid_item_size 400 → 180")
        );
        let theme_error = before.error.clone().expect("missing theme is an error");
        assert!(
            theme_error.contains("missing-theme.toml"),
            "theme error unchanged: {theme_error}"
        );
        assert_eq!(before.config_file_error(), None);

        let saved = render_config_update(Some(raw), &before.settings).unwrap();
        let after = load_config_text(&saved, &dir);
        assert_eq!(after.settings.grid_item_size, 180);
        assert_eq!(after.notice, None);
        assert_eq!(after.error.as_deref(), Some(theme_error.as_str()));
        assert_eq!(after.config_file_error(), None);
    }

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

    /// A config.toml that is not UTF-8 text runs on defaults with an error naming that, and
    /// its stamp is the file's: a save does not then report it as changed outside.
    #[test]
    fn a_config_that_is_not_utf8_is_named_and_stamped() {
        let root = std::env::temp_dir().join(format!("fm-config-latin1-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("config.toml");
        std::fs::write(&path, b"# caf\xe9\n[layout]\nshow_sidebar = false\n").unwrap();

        let loaded = load_config_file(&path, &root).unwrap();
        let stamp = read_file_stamp(&path);
        std::fs::remove_dir_all(&root).unwrap();

        assert!(loaded.error.unwrap().contains("not UTF-8"));
        assert_eq!(loaded.stamp, stamp);
        assert!(loaded.stamp.is_some());
    }

    /// A config.toml that is a symlink into a dotfiles folder stays a link: the save goes to
    /// its target, which keeps its 0600 mode. A plain file keeps its mode too.
    #[test]
    fn saving_writes_through_a_symlink_and_keeps_the_mode() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = std::env::temp_dir().join(format!("fm-config-link-{}", uuid::Uuid::new_v4()));
        let dotfiles = root.join("dotfiles");
        let config_dir = root.join("config");
        std::fs::create_dir_all(&dotfiles).unwrap();
        std::fs::create_dir_all(&config_dir).unwrap();
        let target = dotfiles.join("file-manager.toml");
        std::fs::write(&target, "old\n").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = config_dir.join("config.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        write_config_file(&link, "new\n").unwrap();

        assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
        let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let plain = config_dir.join("plain.toml");
        std::fs::write(&plain, "old\n").unwrap();
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o640)).unwrap();
        write_config_file(&plain, "new\n").unwrap();
        assert_eq!(std::fs::read_to_string(&plain).unwrap(), "new\n");
        let mode = std::fs::metadata(&plain).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
        // A link whose target is missing (dotfiles not checked out yet) stays a link too.
        let dangling = config_dir.join("dangling.toml");
        std::os::unix::fs::symlink("../dotfiles/new.toml", &dangling).unwrap();
        write_config_file(&dangling, "fresh\n").unwrap();
        assert!(
            dangling
                .symlink_metadata()
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            std::fs::read_to_string(dotfiles.join("new.toml")).unwrap(),
            "fresh\n"
        );
        // A chain of links ending at a missing file: every link stays, the file is made.
        let chained = config_dir.join("chained.toml");
        std::os::unix::fs::symlink("mid.toml", dotfiles.join("chain-start.toml")).unwrap();
        std::os::unix::fs::symlink("../dotfiles/chain-start.toml", &chained).unwrap();
        std::os::unix::fs::symlink("real.toml", dotfiles.join("mid.toml")).unwrap();
        write_config_file(&chained, "chained\n").unwrap();
        for link in [
            &chained,
            &dotfiles.join("chain-start.toml"),
            &dotfiles.join("mid.toml"),
        ] {
            assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
        }
        assert_eq!(
            std::fs::read_to_string(dotfiles.join("real.toml")).unwrap(),
            "chained\n"
        );
        // A write that fails leaves no temp file: the rename onto a folder fails after the
        // temp file is written beside it.
        std::fs::create_dir(dotfiles.join("a-folder")).unwrap();
        let onto_folder = config_dir.join("onto-folder.toml");
        std::os::unix::fs::symlink("../dotfiles/a-folder", &onto_folder).unwrap();
        assert!(write_config_file(&onto_folder, "x\n").is_err());
        let leftovers: Vec<_> = std::fs::read_dir(&config_dir)
            .unwrap()
            .chain(std::fs::read_dir(&dotfiles).unwrap())
            .map(|e| e.unwrap().file_name())
            .filter(|n| n.to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
