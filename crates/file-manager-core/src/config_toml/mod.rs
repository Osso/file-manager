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

/// Result of loading `config.toml` + optional external `theme_file`.
#[derive(Debug, Clone)]
pub struct ConfigLoadResult {
    pub settings: AppSettings,
    pub effective_colors: ColorOverrides,
    pub theme_mode_override: Option<bool>,
    pub theme_name: Option<String>,
    pub resolved_theme_path: Option<PathBuf>,
    /// Values in the config that were clamped or ignored. Not an error: after a save
    /// writes the fixed value the notice is gone on reload, while `error` may stay.
    pub notice: Option<String>,
    /// Only an actual config file error (`config.toml: …`) or a theme error.
    pub error: Option<String>,
    /// Stamp of the `config.toml` text these settings came from: what the watcher treats as
    /// already loaded.
    pub stamp: Option<FileStamp>,
}

impl ConfigLoadResult {
    /// Only failures to load the settings file block a reload. A theme error
    /// or a warning about ignored values still leaves usable settings.
    pub fn config_file_error(&self) -> Option<&str> {
        self.error
            .as_deref()
            .filter(|e| e.starts_with("config.toml:"))
    }
}
