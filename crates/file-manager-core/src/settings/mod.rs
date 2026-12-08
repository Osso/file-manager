//! Application settings, defaults, and validation.

use crate::config_toml::{ColorOverrides, CustomScript, GroupBy};
use crate::entry::{KnownFolderKind, ViewMode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

mod persistence;
mod presets;
mod sidebar;

pub use presets::{AccentPreset, IconStyle, SidebarSection, SizeUnit, ThemePreset, WindowBackdrop};

/// Persistent user configuration for File Manager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: ThemePreset,
    pub accent: AccentPreset,
    pub theme_file: Option<String>,
    pub colors: ColorOverrides,
    pub window_backdrop: WindowBackdrop,
    pub backdrop_opacity: u8,
    pub icon_style: IconStyle,
    pub icon_theme: String,
    pub font_family: Option<String>,
    pub mono_font_family: Option<String>,
    pub font_size_px: u8,
    pub mono_font_size_px: u8,
    pub ui_scale_pct: u16,
    pub grid_item_size: u16,
    pub radius: u8,
    pub row_radius: u8,
    pub size_unit: SizeUnit,
    pub default_view_mode: ViewMode,
    pub default_group_by: GroupBy,
    pub show_tabs: bool,
    pub show_brand_title: bool,
    pub show_hidden_files: bool,
    pub show_file_extensions: bool,
    pub show_sidebar: bool,
    pub show_inspector: bool,
    pub calculate_folder_sizes: bool,
    pub use_mft_service: bool,
    pub replace_default_explorer: bool,
    pub intercept_win_e: bool,
    pub win_e_new_window: bool,
    pub keep_running_in_background: bool,
    pub start_minimized_with_windows: bool,
    pub native_context_menu_default: bool,
    pub restore_tabs_on_startup: bool,
    pub sync_gtk_bookmarks: bool,
    pub sidebar_section_order: Vec<SidebarSection>,
    pub hidden_sidebar_sections: Vec<SidebarSection>,
    pub collapsed_sidebar_sections: Vec<SidebarSection>,
    pub quick_access_order: Vec<KnownFolderKind>,
    pub hidden_quick_access: Vec<KnownFolderKind>,
    pub pinned_folders: Vec<PathBuf>,
    /// One-character jump keys of the Favorites modal (Ctrl+F); every pinned folder has one.
    pub favorite_keys: BTreeMap<char, PathBuf>,
    pub scripts: Vec<CustomScript>,
    pub details_col_name: u16,
    pub details_col_modified: u16,
    pub details_col_type: u16,
    pub details_col_size: u16,
    pub quicklook_video_muted: bool,
    pub quicklook_video_volume: u8,
    pub terminal_command: String,
    pub editor_command: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemePreset::FilesSystem,
            accent: AccentPreset::FilesBlue,
            theme_file: None,
            colors: ColorOverrides::default(),
            window_backdrop: WindowBackdrop::None,
            backdrop_opacity: WindowBackdrop::DEFAULT_OPACITY,
            icon_style: IconStyle::SystemFiles,
            icon_theme: "auto".to_string(),
            font_family: None,
            mono_font_family: None,
            font_size_px: 15,
            mono_font_size_px: 13,
            ui_scale_pct: 100,
            grid_item_size: 116,
            radius: 4,
            row_radius: 6,
            size_unit: SizeUnit::Binary,
            default_view_mode: ViewMode::Columns,
            default_group_by: GroupBy::None,
            show_tabs: true,
            show_brand_title: true,
            show_hidden_files: false,
            show_file_extensions: true,
            show_sidebar: true,
            show_inspector: false,
            calculate_folder_sizes: true,
            use_mft_service: true,
            replace_default_explorer: false,
            intercept_win_e: false,
            win_e_new_window: true,
            keep_running_in_background: true,
            start_minimized_with_windows: false,
            native_context_menu_default: false,
            restore_tabs_on_startup: true,
            sync_gtk_bookmarks: true,
            sidebar_section_order: SidebarSection::DEFAULT_ORDER.to_vec(),
            hidden_sidebar_sections: Vec::new(),
            collapsed_sidebar_sections: Vec::new(),
            quick_access_order: Vec::new(),
            hidden_quick_access: Vec::new(),
            pinned_folders: Vec::new(),
            favorite_keys: BTreeMap::new(),
            scripts: Vec::new(),
            details_col_name: 0,
            details_col_modified: 164,
            details_col_type: 144,
            details_col_size: 106,
            quicklook_video_muted: true,
            quicklook_video_volume: 70,
            terminal_command: if cfg!(target_os = "windows") {
                "wt.exe".to_string()
            } else {
                String::new()
            },
            editor_command: "code".to_string(),
        }
    }
}

impl AppSettings {
    /// Clamps numeric ricing/UI fields into safe bounds after parsing user-edited TOML.
    pub fn clamp_values(&mut self) {
        self.backdrop_opacity = WindowBackdrop::clamp_opacity(self.backdrop_opacity);
        self.font_size_px = self.font_size_px.clamp(11, 24);
        self.mono_font_size_px = self.mono_font_size_px.clamp(10, 22);
        self.ui_scale_pct = self.ui_scale_pct.clamp(75, 150);
        self.grid_item_size = self.grid_item_size.clamp(80, 180);
        self.radius = self.radius.min(16);
        self.row_radius = self.row_radius.min(20);
        self.quicklook_video_volume = self.quicklook_video_volume.min(100);
        if self.icon_theme.trim().is_empty() {
            self.icon_theme = "auto".to_string();
        }
    }

    /// Returns `true` when pressing `Win+E` while File Manager is already open should open
    /// a separate window instead of adding a new tab to the active window.
    /// Always opens a separate window when the top tab bar is hidden.
    pub fn should_win_e_open_new_window(&self) -> bool {
        !self.show_tabs || self.win_e_new_window
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_settings_json() {
        let mut settings = AppSettings {
            theme: ThemePreset::FilesLight,
            accent: AccentPreset::FilesBlue,
            show_hidden_files: true,
            ..Default::default()
        };
        assert_eq!(settings.icon_style, IconStyle::SystemFiles);
        assert!(settings.icon_style.uses_system_file_icons());
        assert!(!settings.icon_style.uses_system_folder_icons());
        settings.icon_style = IconStyle::SystemAll;
        assert!(settings.icon_style.uses_system_file_icons());
        assert!(settings.icon_style.uses_system_folder_icons());
        assert!(settings.quicklook_video_muted);
        assert_eq!(settings.quicklook_video_volume, 70);
        settings.quicklook_video_muted = false;
        settings.quicklook_video_volume = 45;
        settings.pin_folder(PathBuf::from(r"X:\File Manager"));

        assert_eq!(settings.window_backdrop, WindowBackdrop::None);
        assert!(!settings.window_backdrop.is_translucent());
        assert_eq!(settings.backdrop_opacity, WindowBackdrop::DEFAULT_OPACITY);
        settings.window_backdrop = WindowBackdrop::Acrylic;
        settings.backdrop_opacity = 65;
        assert!(settings.window_backdrop.is_translucent());
        assert_eq!(settings.details_col_name, 0);
        settings.details_col_name = 280;

        let json = serde_json::to_string(&settings).unwrap();
        let parsed: AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, settings);
    }
}
