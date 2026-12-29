//! Platform-agnostic domain models for File Manager.

pub mod config_toml;
pub mod count;
pub mod entry;
pub mod location;
pub mod mount_table;
pub mod path_complete;
pub mod picker_filter;
pub mod session;
pub mod settings;
pub mod workspace_model;

pub use config_toml::{
    ColorOverrides, ConfigLoadResult, FileStamp, GroupBy, ThemeFile, is_known_config_stamp,
    read_file_stamp, remember_config_stamp,
};
pub use count::{count_noun, format_count};
pub use entry::{
    DriveKind, EntryFlags, FileEntry, FileKind, KnownFolder, KnownFolderKind, PreviewStamp,
    SortColumn, SortSpec, ViewMode, VolumeInfo, classify_extension, cmp_names, is_case_alias,
    rename_entry, rename_no_replace, sort_entries, validate_entry_name,
};
pub use location::{ArchivePath, BreadcrumbSegment, Location, SearchScope};
pub use path_complete::{PathCompletion, complete_directory_path, suggest_path};
pub use picker_filter::{FilterRule, PickerFilter, parse_filters, resolve_filters, stepped_filter};
pub use session::{
    AppSession, DisplayArea, SavedPaneState, SavedWindow, WindowGeometry, resolve_window_restore,
    stand_in_for_missing,
};
pub use settings::{
    AccentPreset, AppSettings, IconStyle, InterfaceSize, SidebarSection, SizeUnit, ThemePreset,
};
pub use workspace_model::{
    DetailsDisplayRow, GridDisplayRow, PaneModel, PickerEntryFilter, SelectionSet, TabModel,
    time_until_next_day,
};
