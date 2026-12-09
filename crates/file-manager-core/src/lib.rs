//! Platform-agnostic domain models for File Manager.

pub mod config_toml;
pub mod entry;
pub mod location;
pub mod path_complete;
pub mod session;
pub mod settings;
pub mod workspace_model;

pub use config_toml::{
    ColorOverrides, ConfigLoadResult, CustomScript, GroupBy, ScriptTarget, ThemeFile, expand_tilde,
    format_hex_color, is_recent_self_save, note_self_save, parse_config_toml, parse_hex_color,
    render_settings_preserving_comments, render_starter_config_toml, resolve_effective_colors,
    resolve_theme_file_path,
};
pub use entry::{
    DriveKind, EntryFlags, FileEntry, FileKind, KnownFolder, KnownFolderKind, SortColumn, SortSpec,
    ViewMode, VolumeInfo, classify_extension, sort_entries,
};
pub use location::{BreadcrumbSegment, Location, SearchScope};
pub use path_complete::{PathCompletion, complete_directory_path, suggest_path};
pub use session::{
    AppSession, DisplayArea, SavedPaneState, SavedTabState, WindowGeometry, resolve_window_restore,
};
pub use settings::{
    AccentPreset, AppSettings, IconStyle, InterfaceSize, SidebarSection, SizeUnit, ThemePreset,
    WindowBackdrop,
};
pub use workspace_model::{
    DetailsDisplayRow, GridDisplayRow, PaneModel, PaneSide, SelectionSet, TabModel,
    entry_group_bucket,
};
