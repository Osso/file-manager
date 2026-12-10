//! Configuration types and TOML conversion entry points.

use crate::settings::AppSettings;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

mod config_stamp;
mod parse;
mod render;
mod starter;
mod theme;

pub use config_stamp::{
    FileStamp, content_stamp, is_known_config_stamp, read_file_stamp, remember_config_stamp,
};
pub use parse::parse_config_toml;
pub use render::{render_settings_preserving_comments, render_starter_config_toml};
pub use theme::{
    ColorOverrides, ThemeFile, expand_tilde, format_hex_color, parse_hex_color,
    resolve_effective_colors, resolve_theme_file_path,
};

/// Grouping mode for Details and Grid file views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupBy {
    #[default]
    #[serde(alias = "None")]
    None,
    #[serde(alias = "Type", alias = "kind", alias = "Kind")]
    Type,
    #[serde(
        alias = "DateModified",
        alias = "date",
        alias = "Date",
        alias = "modified"
    )]
    DateModified,
}

impl GroupBy {
    pub const ALL: [Self; 3] = [Self::None, Self::Type, Self::DateModified];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Type => "Type",
            Self::DateModified => "Date Modified",
        }
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Type => "type",
            Self::DateModified => "date_modified",
        }
    }
}

/// Target filter determining when a user custom script appears in context menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptTarget {
    #[default]
    #[serde(alias = "Any")]
    Any,
    #[serde(alias = "Files", alias = "file")]
    Files,
    #[serde(alias = "Folders", alias = "folder", alias = "dirs")]
    Folders,
    #[serde(alias = "Background", alias = "bg", alias = "directory")]
    Background,
}

impl ScriptTarget {
    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Files => "files",
            Self::Folders => "folders",
            Self::Background => "background",
        }
    }
}

/// User-defined context menu script entry configurable via `[[scripts]]` in `config.toml`
/// or auto-discovered from `<config_dir>/scripts/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomScript {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Optional lowercase file extensions (without leading dot, e.g. `["png", "jpg"]`).
    /// Empty means match any extension.
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub target: ScriptTarget,
    /// When `true`, launches inside the user's configured terminal instead of detached silently.
    #[serde(default)]
    pub terminal: bool,
    /// When `true`, asks for confirmation before running.
    #[serde(default)]
    pub confirm: bool,
}

impl Default for CustomScript {
    fn default() -> Self {
        Self {
            name: String::new(),
            command: String::new(),
            args: Vec::new(),
            extensions: Vec::new(),
            target: ScriptTarget::Any,
            terminal: false,
            confirm: false,
        }
    }
}

impl CustomScript {
    /// Returns `true` when this script matches the current selection context.
    pub fn matches_selection(
        &self,
        is_background: bool,
        has_files: bool,
        has_folders: bool,
        selected_extensions: &[String],
    ) -> bool {
        if self.name.trim().is_empty() || self.command.trim().is_empty() {
            return false;
        }
        if is_background {
            return matches!(self.target, ScriptTarget::Background | ScriptTarget::Any);
        }
        let target_ok = match self.target {
            ScriptTarget::Any => true,
            ScriptTarget::Files => has_files && !has_folders,
            ScriptTarget::Folders => has_folders && !has_files,
            ScriptTarget::Background => false,
        };
        if !target_ok {
            return false;
        }
        if self.extensions.is_empty() {
            return true;
        }
        !selected_extensions.is_empty()
            && selected_extensions.iter().all(|ext| {
                self.extensions
                    .iter()
                    .any(|allowed| allowed.trim_start_matches('.').eq_ignore_ascii_case(ext))
            })
    }
}

/// Result of loading `config.toml` + optional external `theme_file`.
#[derive(Debug, Clone)]
pub struct ConfigLoadResult {
    pub settings: AppSettings,
    pub effective_colors: ColorOverrides,
    pub theme_mode_override: Option<bool>,
    pub theme_name: Option<String>,
    pub resolved_theme_path: Option<PathBuf>,
    pub error: Option<String>,
    /// Stamp of the `config.toml` text these settings came from: what the watcher treats as
    /// already loaded.
    pub stamp: Option<FileStamp>,
}
