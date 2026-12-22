//! Application settings, defaults, and validation.

use crate::config_toml::{ColorOverrides, GroupBy};
use crate::entry::{KnownFolderKind, ViewMode};
use std::collections::BTreeMap;
use std::path::PathBuf;

mod persistence;
pub(crate) use persistence::{remove_temp_file, write_synced};
mod presets;
mod sidebar;

pub use presets::{AccentPreset, IconStyle, InterfaceSize, SidebarSection, SizeUnit, ThemePreset};

/// Persistent user configuration for File Manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub theme: ThemePreset,
    pub accent: AccentPreset,
    pub theme_file: Option<String>,
    pub colors: ColorOverrides,
    pub icon_style: IconStyle,
    pub icon_theme: String,
    pub font_family: Option<String>,
    pub mono_font_family: Option<String>,
    pub font_size_px: u8,
    pub mono_font_size_px: u8,
    pub reduce_motion: bool,
    pub interface_size: InterfaceSize,
    pub grid_item_size: u16,
    pub radius: u8,
    pub row_radius: u8,
    pub size_unit: SizeUnit,
    pub default_view_mode: ViewMode,
    pub default_group_by: GroupBy,
    pub show_hidden_files: bool,
    pub show_file_extensions: bool,
    pub show_sidebar: bool,
    pub calculate_folder_sizes: bool,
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
    /// Keys by action id, for the actions whose keys differ from their defaults. The app
    /// knows the actions and checks the keys.
    pub keybindings: BTreeMap<String, Vec<String>>,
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
            accent: AccentPreset::System,
            theme_file: None,
            colors: ColorOverrides::default(),
            icon_style: IconStyle::SystemFiles,
            icon_theme: "auto".to_string(),
            font_family: None,
            mono_font_family: None,
            font_size_px: 15,
            mono_font_size_px: 13,
            reduce_motion: false,
            interface_size: InterfaceSize::Normal,
            grid_item_size: 116,
            radius: 4,
            row_radius: 6,
            size_unit: SizeUnit::Binary,
            default_view_mode: ViewMode::Columns,
            default_group_by: GroupBy::None,
            show_hidden_files: false,
            show_file_extensions: true,
            show_sidebar: true,
            calculate_folder_sizes: true,
            restore_tabs_on_startup: true,
            sync_gtk_bookmarks: true,
            sidebar_section_order: SidebarSection::DEFAULT_ORDER.to_vec(),
            hidden_sidebar_sections: Vec::new(),
            collapsed_sidebar_sections: Vec::new(),
            quick_access_order: Vec::new(),
            hidden_quick_access: Vec::new(),
            pinned_folders: Vec::new(),
            favorite_keys: BTreeMap::new(),
            keybindings: BTreeMap::new(),
            details_col_name: 0,
            details_col_modified: 164,
            details_col_type: 144,
            details_col_size: 106,
            quicklook_video_muted: true,
            quicklook_video_volume: 70,
            terminal_command: String::new(),
            editor_command: "code".to_string(),
        }
    }
}

impl AppSettings {
    /// Clamps numeric ricing/UI fields into safe bounds after parsing user-edited TOML; returns
    /// what was changed ("font_size_px 40 → 24").
    pub fn clamp_values(&mut self) -> Vec<String> {
        let mut changed = Vec::new();
        clamp_into("font_size_px", &mut self.font_size_px, 11, 24, &mut changed);
        clamp_into(
            "mono_font_size_px",
            &mut self.mono_font_size_px,
            10,
            22,
            &mut changed,
        );
        clamp_into(
            "grid_item_size",
            &mut self.grid_item_size,
            80,
            180,
            &mut changed,
        );
        clamp_into("radius", &mut self.radius, 0, 16, &mut changed);
        clamp_into("row_radius", &mut self.row_radius, 0, 20, &mut changed);
        clamp_into(
            "quicklook_video_volume",
            &mut self.quicklook_video_volume,
            0,
            100,
            &mut changed,
        );
        if self.icon_theme.trim().is_empty() {
            self.icon_theme = "auto".to_string();
        }
        changed
    }
}

/// Clamps `value` into `min..=max`; a change is noted in `changed`.
fn clamp_into<T: Ord + Copy + std::fmt::Display>(
    name: &str,
    value: &mut T,
    min: T,
    max: T,
    changed: &mut Vec<String>,
) {
    let clamped = (*value).clamp(min, max);
    if clamped != *value {
        changed.push(format!("{name} {value} → {clamped}"));
        *value = clamped;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_settings_through_config_toml() {
        let mut settings = AppSettings {
            theme: ThemePreset::FilesLight,
            accent: AccentPreset::FilesBlue,
            reduce_motion: true,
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
        settings.pin_folder(PathBuf::from("/data/File Manager"));

        assert_eq!(settings.details_col_name, 0);
        settings.details_col_name = 280;
        settings.colors.bg_base = Some(0x1e1e2e);
        settings.colors.accent = Some(0x89b4fa);
        settings.colors.danger_fg = Some(0xffffff);
        settings.quick_access_order = vec![KnownFolderKind::Music, KnownFolderKind::Desktop];
        settings.hidden_quick_access = vec![KnownFolderKind::Videos];
        settings.hidden_sidebar_sections = vec![SidebarSection::Drives];
        settings.collapsed_sidebar_sections = vec![SidebarSection::QuickAccess];

        let toml_text = crate::config_toml::render_settings_preserving_comments(None, &settings);
        let parsed = crate::config_toml::parse_config_toml(&toml_text)
            .unwrap()
            .settings;
        assert_eq!(parsed, settings);
    }
}
