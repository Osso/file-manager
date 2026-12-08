use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config_toml::{
    ColorOverrides, ConfigLoadResult, CustomScript, GroupBy, note_self_save, parse_config_toml,
    render_settings_preserving_comments, render_starter_config_toml, resolve_effective_colors,
};
use crate::entry::{KnownFolder, KnownFolderKind, ViewMode};
use crate::network::NetworkConnection;

/// Base surface theme preset. Files palettes appear first, followed by Obsidian Dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemePreset {
    /// Automatically follows the OS light/dark theme using the Files palettes.
    #[default]
    #[serde(alias = "files_system", alias = "system")]
    FilesSystem,
    /// Fluent/WinUI 3 Files Dark palette.
    #[serde(alias = "files_dark", alias = "dark")]
    FilesDark,
    /// Fluent/WinUI 3 Files Light palette.
    #[serde(alias = "files_light", alias = "light")]
    FilesLight,
    /// Neutral Carbon Black flat-dark Obsidian palette.
    #[serde(alias = "obsidian_dark", alias = "obsidian")]
    ObsidianDark,
}

impl ThemePreset {
    /// Ordered list for Settings UI: Files palettes first, then Obsidian.
    pub const ALL: [Self; 4] = [
        Self::FilesSystem,
        Self::FilesDark,
        Self::FilesLight,
        Self::ObsidianDark,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::FilesSystem => "System (Files)",
            Self::FilesDark => "Files Dark",
            Self::FilesLight => "Files Light",
            Self::ObsidianDark => "Obsidian Dark",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::FilesSystem => "System",
            Self::FilesDark => "Files Dark",
            Self::FilesLight => "Files Light",
            Self::ObsidianDark => "Obsidian",
        }
    }

    /// Resolves whether the effective surface palette is dark given the OS preference.
    pub fn resolves_dark(self, system_is_dark: bool) -> bool {
        match self {
            Self::FilesSystem => system_is_dark,
            Self::FilesDark | Self::ObsidianDark => true,
            Self::FilesLight => false,
        }
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::FilesSystem => "files_system",
            Self::FilesDark => "files_dark",
            Self::FilesLight => "files_light",
            Self::ObsidianDark => "obsidian_dark",
        }
    }
}

/// Accent color presets: Files accents first, followed by Obsidian accents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AccentPreset {
    /// Files attention blue (`#50C0FF` dark / `#0070CB` light).
    #[default]
    #[serde(alias = "files_blue", alias = "blue")]
    FilesBlue,
    /// Files Windows blue (`#0078D7`).
    #[serde(alias = "files_cobalt", alias = "cobalt")]
    FilesCobalt,
    /// Files mint/teal (`#00B294`).
    #[serde(alias = "files_teal", alias = "teal", alias = "mint")]
    FilesTeal,
    /// Obsidian Emerald (`#34D399`).
    #[serde(alias = "emerald")]
    Emerald,
    /// Obsidian Violet (`#A78BFA`).
    #[serde(alias = "violet", alias = "purple")]
    Violet,
    /// Obsidian Monochrome (`#E4E4E7` dark / `#27272A` light).
    #[serde(alias = "monochrome", alias = "mono")]
    Monochrome,
}

impl AccentPreset {
    /// Ordered list for Settings UI: Files colors first, then Obsidian colors.
    pub const ALL: [Self; 6] = [
        Self::FilesBlue,
        Self::FilesCobalt,
        Self::FilesTeal,
        Self::Emerald,
        Self::Violet,
        Self::Monochrome,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::FilesBlue => "Files Blue",
            Self::FilesCobalt => "Files Cobalt",
            Self::FilesTeal => "Files Mint",
            Self::Emerald => "Obsidian Emerald",
            Self::Violet => "Obsidian Violet",
            Self::Monochrome => "Obsidian Mono",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::FilesBlue => "Files Blue",
            Self::FilesCobalt => "Cobalt",
            Self::FilesTeal => "Mint",
            Self::Emerald => "Emerald",
            Self::Violet => "Violet",
            Self::Monochrome => "Mono",
        }
    }

    /// Primary accent hex adapted for dark vs. light surfaces.
    pub fn primary_hex_for(self, is_dark: bool) -> u32 {
        match (self, is_dark) {
            (Self::FilesBlue, true) => 0x50c0ff,
            (Self::FilesBlue, false) => 0x0070cb,
            (Self::FilesCobalt, true) => 0x4cc2ff,
            (Self::FilesCobalt, false) => 0x0078d7,
            (Self::FilesTeal, true) => 0x00b7c3,
            (Self::FilesTeal, false) => 0x008b74,
            (Self::Emerald, true) => 0x34d399,
            (Self::Emerald, false) => 0x059669,
            (Self::Violet, true) => 0xa78bfa,
            (Self::Violet, false) => 0x7c3aed,
            (Self::Monochrome, true) => 0xe4e4e7,
            (Self::Monochrome, false) => 0x27272a,
        }
    }

    pub fn hover_hex_for(self, is_dark: bool) -> u32 {
        match (self, is_dark) {
            (Self::FilesBlue, true) => 0x6eccff,
            (Self::FilesBlue, false) => 0x005fb8,
            (Self::FilesCobalt, true) => 0x6bd0ff,
            (Self::FilesCobalt, false) => 0x0067c0,
            (Self::FilesTeal, true) => 0x24c9d4,
            (Self::FilesTeal, false) => 0x007561,
            (Self::Emerald, true) => 0x10b981,
            (Self::Emerald, false) => 0x047857,
            (Self::Violet, true) => 0x8b5cf6,
            (Self::Violet, false) => 0x6d28d9,
            (Self::Monochrome, true) => 0xf4f4f5,
            (Self::Monochrome, false) => 0x18181b,
        }
    }

    pub fn active_hex_for(self, is_dark: bool) -> u32 {
        match (self, is_dark) {
            (Self::FilesBlue, true) => 0x38b2f5,
            (Self::FilesBlue, false) => 0x00529e,
            (Self::FilesCobalt, true) => 0x2db3f5,
            (Self::FilesCobalt, false) => 0x0058a6,
            (Self::FilesTeal, true) => 0x009da8,
            (Self::FilesTeal, false) => 0x006150,
            (Self::Emerald, true) => 0x059669,
            (Self::Emerald, false) => 0x065f46,
            (Self::Violet, true) => 0x7c3aed,
            (Self::Violet, false) => 0x5b21b6,
            (Self::Monochrome, true) => 0xd4d4d8,
            (Self::Monochrome, false) => 0x09090b,
        }
    }

    pub fn text_on_accent_hex_for(self, is_dark: bool) -> u32 {
        if is_dark { 0x000000 } else { 0xffffff }
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::FilesBlue => "files_blue",
            Self::FilesCobalt => "files_cobalt",
            Self::FilesTeal => "files_teal",
            Self::Emerald => "emerald",
            Self::Violet => "violet",
            Self::Monochrome => "monochrome",
        }
    }
}

/// Optional window translucency and Windows DWM backdrop material.
/// Defaults to `None` (crisp flat opaque surfaces).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WindowBackdrop {
    /// Standard solid opaque surfaces (default).
    #[default]
    #[serde(alias = "none", alias = "off")]
    None,
    /// Frosted Acrylic blur revealing live windows and desktop behind TExplorer.
    #[serde(alias = "acrylic")]
    Acrylic,
    /// Windows 11 Mica wallpaper-tinted surface material (falls back to Acrylic on Windows 10).
    #[serde(alias = "mica")]
    Mica,
    /// Windows 11 Mica Alt (tabbed-window) deeper wallpaper-tinted surface material.
    #[serde(alias = "mica_alt")]
    MicaAlt,
    /// Pure alpha transparency without background blur.
    #[serde(alias = "transparent")]
    Transparent,
}

impl WindowBackdrop {
    /// Ordered choices for the Settings -> Appearance selector.
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::Acrylic,
        Self::Mica,
        Self::MicaAlt,
        Self::Transparent,
    ];

    /// Minimum surface tint opacity percentage supported by the backdrop slider.
    pub const MIN_OPACITY: u8 = 0;

    /// Maximum surface tint opacity percentage supported by the backdrop slider.
    pub const MAX_OPACITY: u8 = 100;

    /// Default surface tint opacity percentage when a translucent backdrop is active.
    pub const DEFAULT_OPACITY: u8 = 78;

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Off",
            Self::Acrylic => "Acrylic",
            Self::Mica => "Mica",
            Self::MicaAlt => "Mica Alt",
            Self::Transparent => "Transparent",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::None => "Solid flat surfaces with maximum contrast (default).",
            Self::Acrylic => {
                "Frosted glass blur behind the window using Windows Acrylic (smooth DWM on Win11)."
            }
            Self::Mica => {
                "Subtle Windows 11 Mica material tinted by your desktop wallpaper (Acrylic fallback on Win10)."
            }
            Self::MicaAlt => {
                "Richer Windows 11 Mica Alt material designed for tabbed explorer windows."
            }
            Self::Transparent => {
                "Clean see-through glass tint over windows behind TExplorer without blur."
            }
        }
    }

    #[inline]
    pub fn is_translucent(self) -> bool {
        !matches!(self, Self::None)
    }

    #[inline]
    pub fn clamp_opacity(opacity: u8) -> u8 {
        opacity.clamp(Self::MIN_OPACITY, Self::MAX_OPACITY)
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Acrylic => "acrylic",
            Self::Mica => "mica",
            Self::MicaAlt => "mica_alt",
            Self::Transparent => "transparent",
        }
    }
}

/// Byte size formatting standard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SizeUnit {
    #[default]
    #[serde(alias = "binary")]
    Binary,
    #[serde(alias = "decimal")]
    Decimal,
}

impl SizeUnit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Binary => "Binary (KiB / MiB / GiB)",
            Self::Decimal => "Decimal (KB / MB / GB)",
        }
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::Binary => "binary",
            Self::Decimal => "decimal",
        }
    }
}

/// File and folder icon rendering mode across file lists, Grid view, Global Search, and Inspector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum IconStyle {
    /// Native Windows shell icons for files (`.dll`, `.exe`, `.lnk`, `.pdf`, etc.),
    /// while preserving TExplorer's built-in minimalist vector icons for folders.
    #[default]
    #[serde(alias = "system_files")]
    SystemFiles,
    /// Native Windows shell icons for both files and folders (including custom `desktop.ini`
    /// and Windows special folders).
    #[serde(alias = "system_all")]
    SystemAll,
    /// Built-in minimalist Lucide vector icons for all files and folders.
    #[serde(alias = "minimal")]
    Minimal,
}

impl IconStyle {
    pub const ALL: [Self; 3] = [Self::SystemFiles, Self::SystemAll, Self::Minimal];

    pub fn label(self) -> &'static str {
        match self {
            Self::SystemFiles => "System Files",
            Self::SystemAll => "All System",
            Self::Minimal => "Minimal",
        }
    }

    pub fn uses_system_file_icons(self) -> bool {
        matches!(self, Self::SystemFiles | Self::SystemAll)
    }

    pub fn uses_system_folder_icons(self) -> bool {
        matches!(self, Self::SystemAll)
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::SystemFiles => "system_files",
            Self::SystemAll => "system_all",
            Self::Minimal => "minimal",
        }
    }
}

/// Configurable top-level navigation categories rendered in the left sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarSection {
    QuickAccess,
    Pinned,
    Drives,
    Network,
    LinuxWsl,
}

impl SidebarSection {
    /// Default vertical order for left sidebar categories.
    pub const DEFAULT_ORDER: [Self; 5] = [
        Self::QuickAccess,
        Self::Pinned,
        Self::Drives,
        Self::Network,
        Self::LinuxWsl,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::QuickAccess => "Quick Access",
            Self::Pinned => "Pinned",
            Self::Drives => "Drives",
            Self::Network => "Network",
            Self::LinuxWsl => "Linux / WSL",
        }
    }

    pub fn header_label(self) -> &'static str {
        match self {
            Self::QuickAccess => "QUICK ACCESS",
            Self::Pinned => "PINNED",
            Self::Drives => "DRIVES",
            Self::Network => "NETWORK",
            Self::LinuxWsl => "LINUX / WSL",
        }
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::QuickAccess => "quick_access",
            Self::Pinned => "pinned",
            Self::Drives => "drives",
            Self::Network => "network",
            Self::LinuxWsl => "linux_wsl",
        }
    }
}

/// Persistent user configuration for TExplorer.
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
    pub auto_check_updates: bool,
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
    pub network_connections: Vec<NetworkConnection>,
    pub scripts: Vec<CustomScript>,
    pub show_sidebar_p2p_row: bool,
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
            default_view_mode: ViewMode::Details,
            default_group_by: GroupBy::None,
            show_tabs: true,
            show_brand_title: true,
            show_hidden_files: false,
            show_file_extensions: true,
            show_sidebar: true,
            show_inspector: false,
            calculate_folder_sizes: true,
            use_mft_service: true,
            auto_check_updates: true,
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
            network_connections: Vec::new(),
            scripts: Vec::new(),
            show_sidebar_p2p_row: false,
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

    /// Returns the platform config directory path for TExplorer:
    /// - Linux: `$XDG_CONFIG_HOME/texplorer` (`~/.config/texplorer`)
    /// - Windows / macOS: `%APPDATA%\TExplorer` / `~/Library/Application Support/TExplorer`
    pub fn config_dir() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        #[cfg(target_os = "linux")]
        {
            base.join("texplorer")
        }
        #[cfg(not(target_os = "linux"))]
        {
            base.join("TExplorer")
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

    /// Candidate legacy `settings.json` paths (including pre-v1.1 capitalized `~/.config/TExplorer` on Linux).
    fn legacy_json_candidates() -> Vec<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let mut out = vec![Self::config_dir().join("settings.json")];
            if let Some(base) = dirs::config_dir() {
                out.push(base.join("TExplorer").join("settings.json"));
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
                    let (effective_colors, theme_mode_override, theme_name, resolved_theme_path, theme_err) =
                        resolve_effective_colors(&settings, &dir);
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

        // One-time migration from legacy `settings.json` (or `~/.config/TExplorer/settings.json`).
        for legacy_path in Self::legacy_json_candidates() {
            if let Ok(raw) = std::fs::read_to_string(&legacy_path) {
                let (mut parsed, _) = Self::parse_with_migration(&raw);
                parsed.clamp_values();
                let _ = parsed.save();
                let (effective_colors, theme_mode_override, theme_name, resolved_theme_path, theme_err) =
                    resolve_effective_colors(&parsed, &dir);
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

    /// Returns `true` when pressing `Win+E` while TExplorer is already open should open
    /// a separate window instead of adding a new tab to the active window.
    /// Always opens a separate window when the top tab bar is hidden.
    pub fn should_win_e_open_new_window(&self) -> bool {
        !self.show_tabs || self.win_e_new_window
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

    /// Pins a folder to the sidebar if not already present.
    pub fn pin_folder(&mut self, path: PathBuf) -> bool {
        if self.pinned_folders.iter().any(|p| p == &path) {
            return false;
        }
        self.pinned_folders.push(path);
        true
    }

    /// Removes a pinned folder from the sidebar.
    pub fn unpin_folder(&mut self, path: &std::path::Path) -> bool {
        let before = self.pinned_folders.len();
        self.pinned_folders.retain(|p| p != path);
        self.pinned_folders.len() != before
    }

    /// Returns `true` when `kind` is visible in Quick Access.
    pub fn is_quick_access_visible(&self, kind: KnownFolderKind) -> bool {
        !self.hidden_quick_access.contains(&kind)
    }

    /// Hides a standard Quick Access folder (e.g. Pictures, Music, Videos).
    pub fn hide_quick_access(&mut self, kind: KnownFolderKind) -> bool {
        if self.hidden_quick_access.contains(&kind) {
            return false;
        }
        self.hidden_quick_access.push(kind);
        true
    }

    /// Toggles visibility of a standard Quick Access folder.
    pub fn toggle_quick_access(&mut self, kind: KnownFolderKind) {
        if let Some(pos) = self.hidden_quick_access.iter().position(|k| *k == kind) {
            self.hidden_quick_access.remove(pos);
        } else {
            self.hidden_quick_access.push(kind);
        }
    }

    /// Returns `available` Quick Access folders ordered according to `quick_access_order`,
    /// appending any remaining folders in their natural discovery order.
    pub fn ordered_quick_access(&self, available: &[KnownFolder]) -> Vec<KnownFolder> {
        let mut out = Vec::with_capacity(available.len());
        for &kind in &self.quick_access_order {
            if let Some(folder) = available.iter().find(|f| f.kind == kind)
                && !out.iter().any(|existing: &KnownFolder| existing.kind == kind)
            {
                out.push(folder.clone());
            }
        }
        for folder in available {
            if !out.iter().any(|existing| existing.kind == folder.kind) {
                out.push(folder.clone());
            }
        }
        out
    }

    /// Moves a Quick Access folder up (`delta = -1`) or down (`delta = 1`) relative to `available`.
    pub fn move_quick_access(
        &mut self,
        kind: KnownFolderKind,
        delta: isize,
        available: &[KnownFolder],
    ) -> bool {
        let mut order: Vec<KnownFolderKind> = self
            .ordered_quick_access(available)
            .into_iter()
            .map(|f| f.kind)
            .collect();
        let Some(idx) = order.iter().position(|k| *k == kind) else {
            return false;
        };
        let target = idx as isize + delta;
        if target < 0 || target as usize >= order.len() {
            return false;
        }
        order.swap(idx, target as usize);
        self.quick_access_order = order;
        true
    }

    /// Reorders Quick Access by dragging `from` onto `to`.
    pub fn reorder_quick_access(
        &mut self,
        from: KnownFolderKind,
        to: KnownFolderKind,
        available: &[KnownFolder],
    ) -> bool {
        if from == to {
            return false;
        }
        let mut order: Vec<KnownFolderKind> = self
            .ordered_quick_access(available)
            .into_iter()
            .map(|f| f.kind)
            .collect();
        let (Some(from_idx), Some(to_idx)) = (
            order.iter().position(|k| *k == from),
            order.iter().position(|k| *k == to),
        ) else {
            return false;
        };
        let item = order.remove(from_idx);
        order.insert(to_idx, item);
        self.quick_access_order = order;
        true
    }

    /// Returns `true` when Quick Access folder order or visibility differs from defaults.
    pub fn has_custom_quick_access(&self, available: &[KnownFolder]) -> bool {
        if !self.hidden_quick_access.is_empty() {
            return true;
        }
        let default_kinds: Vec<KnownFolderKind> = available.iter().map(|f| f.kind).collect();
        let current_kinds: Vec<KnownFolderKind> = self
            .ordered_quick_access(available)
            .into_iter()
            .map(|f| f.kind)
            .collect();
        current_kinds != default_kinds
    }

    /// Restores default Quick Access folder ordering and visibility.
    pub fn reset_quick_access(&mut self) {
        self.quick_access_order.clear();
        self.hidden_quick_access.clear();
    }

    /// Returns all sidebar sections deduplicated in the user's configured order,
    /// appending any newly introduced sections in their default relative order.
    pub fn normalized_sidebar_order(&self) -> Vec<SidebarSection> {
        let mut out = Vec::with_capacity(SidebarSection::DEFAULT_ORDER.len());
        for &sec in &self.sidebar_section_order {
            if !out.contains(&sec) {
                out.push(sec);
            }
        }
        for sec in SidebarSection::DEFAULT_ORDER {
            if !out.contains(&sec) {
                out.push(sec);
            }
        }
        out
    }

    /// Returns `true` when `section` is enabled to appear in the left sidebar.
    pub fn is_sidebar_section_visible(&self, section: SidebarSection) -> bool {
        !self.hidden_sidebar_sections.contains(&section)
    }

    /// Toggles whether `section` is shown in the left sidebar.
    pub fn toggle_sidebar_section_visible(&mut self, section: SidebarSection) {
        if let Some(pos) = self
            .hidden_sidebar_sections
            .iter()
            .position(|s| *s == section)
        {
            self.hidden_sidebar_sections.remove(pos);
        } else {
            self.hidden_sidebar_sections.push(section);
        }
    }

    /// Returns `true` when `section` is currently collapsed in the left sidebar.
    pub fn is_sidebar_section_collapsed(&self, section: SidebarSection) -> bool {
        self.collapsed_sidebar_sections.contains(&section)
    }

    /// Toggles collapsed/expanded state of `section` in the left sidebar.
    pub fn toggle_sidebar_section_collapsed(&mut self, section: SidebarSection) {
        if let Some(pos) = self
            .collapsed_sidebar_sections
            .iter()
            .position(|s| *s == section)
        {
            self.collapsed_sidebar_sections.remove(pos);
        } else {
            self.collapsed_sidebar_sections.push(section);
        }
    }

    /// Moves `section` up (`delta = -1`) or down (`delta = 1`) in `sidebar_section_order`.
    pub fn move_sidebar_section(&mut self, section: SidebarSection, delta: isize) -> bool {
        let mut order = self.normalized_sidebar_order();
        let Some(idx) = order.iter().position(|s| *s == section) else {
            return false;
        };
        let target = idx as isize + delta;
        if target < 0 || target as usize >= order.len() {
            return false;
        }
        order.swap(idx, target as usize);
        self.sidebar_section_order = order;
        true
    }

    /// Reorders sidebar sections by dragging `from` onto `to`.
    pub fn reorder_sidebar_section(&mut self, from: SidebarSection, to: SidebarSection) -> bool {
        if from == to {
            return false;
        }
        let mut order = self.normalized_sidebar_order();
        let (Some(from_idx), Some(to_idx)) = (
            order.iter().position(|s| *s == from),
            order.iter().position(|s| *s == to),
        ) else {
            return false;
        };
        let item = order.remove(from_idx);
        order.insert(to_idx, item);
        self.sidebar_section_order = order;
        true
    }

    /// Returns `true` when sidebar section order or visibility differs from defaults.
    pub fn has_custom_sidebar_sections(&self) -> bool {
        self.normalized_sidebar_order().as_slice() != SidebarSection::DEFAULT_ORDER
            || !self.hidden_sidebar_sections.is_empty()
    }

    /// Restores default sidebar section ordering and visibility.
    pub fn reset_sidebar_sections(&mut self) {
        self.sidebar_section_order = SidebarSection::DEFAULT_ORDER.to_vec();
        self.hidden_sidebar_sections.clear();
        self.collapsed_sidebar_sections.clear();
    }

    /// Reorders pinned sidebar folders by dragging `from` onto `to`.
    pub fn reorder_pinned_folder(&mut self, from: &Path, to: &Path) -> bool {
        let same = |a: &Path, b: &Path| {
            #[cfg(target_os = "windows")]
            {
                a.to_string_lossy()
                    .eq_ignore_ascii_case(&b.to_string_lossy())
            }
            #[cfg(not(target_os = "windows"))]
            {
                a == b
            }
        };
        if same(from, to) {
            return false;
        }
        let (Some(from_idx), Some(to_idx)) = (
            self.pinned_folders.iter().position(|p| same(p, from)),
            self.pinned_folders.iter().position(|p| same(p, to)),
        ) else {
            return false;
        };
        let item = self.pinned_folders.remove(from_idx);
        self.pinned_folders.insert(to_idx, item);
        true
    }

    /// Inserts or updates a saved network connection profile by `id`.
    pub fn upsert_network_connection(&mut self, conn: NetworkConnection) {
        if let Some(existing) = self
            .network_connections
            .iter_mut()
            .find(|c| c.id == conn.id)
        {
            *existing = conn;
        } else {
            self.network_connections.push(conn);
        }
    }

    /// Removes a saved network connection profile by `id`.
    pub fn remove_network_connection(&mut self, id: Uuid) -> bool {
        let before = self.network_connections.len();
        self.network_connections.retain(|c| c.id != id);
        self.network_connections.len() != before
    }

    /// Looks up a saved network connection profile by `id`.
    pub fn network_connection(&self, id: Uuid) -> Option<&NetworkConnection> {
        self.network_connections.iter().find(|c| c.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_sections_reorder_hide_collapse_and_normalize() {
        let mut s = AppSettings {
            sidebar_section_order: vec![SidebarSection::Drives, SidebarSection::Drives],
            ..Default::default()
        };
        // Normalizing deduplicates and appends missing sections in default order.
        assert_eq!(
            s.normalized_sidebar_order(),
            vec![
                SidebarSection::Drives,
                SidebarSection::QuickAccess,
                SidebarSection::Pinned,
                SidebarSection::Network,
                SidebarSection::LinuxWsl,
            ]
        );
        // Boundary checks & swapping.
        assert!(!s.move_sidebar_section(SidebarSection::Drives, -1));
        assert!(s.move_sidebar_section(SidebarSection::Drives, 1));
        assert_eq!(s.normalized_sidebar_order()[0], SidebarSection::QuickAccess);
        assert_eq!(s.normalized_sidebar_order()[1], SidebarSection::Drives);

        // Drag-and-drop reorder inserts `from` at `to`'s position.
        assert!(s.reorder_sidebar_section(SidebarSection::LinuxWsl, SidebarSection::QuickAccess));
        assert_eq!(s.normalized_sidebar_order()[0], SidebarSection::LinuxWsl);
        assert_eq!(s.normalized_sidebar_order()[1], SidebarSection::QuickAccess);

        // Visibility & collapse toggles.
        assert!(s.is_sidebar_section_visible(SidebarSection::LinuxWsl));
        s.toggle_sidebar_section_visible(SidebarSection::LinuxWsl);
        assert!(!s.is_sidebar_section_visible(SidebarSection::LinuxWsl));

        assert!(!s.is_sidebar_section_collapsed(SidebarSection::Drives));
        s.toggle_sidebar_section_collapsed(SidebarSection::Drives);
        assert!(s.is_sidebar_section_collapsed(SidebarSection::Drives));

        assert!(s.has_custom_sidebar_sections());
        s.reset_sidebar_sections();
        assert!(!s.has_custom_sidebar_sections());
        assert!(s.is_sidebar_section_visible(SidebarSection::LinuxWsl));
        assert!(!s.is_sidebar_section_collapsed(SidebarSection::Drives));
    }

    #[test]
    fn quick_access_items_reorder_and_reset() {
        let available = vec![
            KnownFolder {
                kind: KnownFolderKind::Desktop,
                name: "Desktop".to_string(),
                path: PathBuf::from(r"C:\Users\Demo\Desktop"),
            },
            KnownFolder {
                kind: KnownFolderKind::Downloads,
                name: "Downloads".to_string(),
                path: PathBuf::from(r"C:\Users\Demo\Downloads"),
            },
            KnownFolder {
                kind: KnownFolderKind::Documents,
                name: "Documents".to_string(),
                path: PathBuf::from(r"C:\Users\Demo\Documents"),
            },
        ];

        let mut s = AppSettings::default();
        assert!(!s.has_custom_quick_access(&available));
        assert!(!s.move_quick_access(KnownFolderKind::Desktop, -1, &available));
        assert!(s.move_quick_access(KnownFolderKind::Documents, -1, &available));
        assert!(s.has_custom_quick_access(&available));
        assert!(s.reorder_quick_access(
            KnownFolderKind::Downloads,
            KnownFolderKind::Desktop,
            &available
        ));
        assert_eq!(
            s.ordered_quick_access(&available)[0].kind,
            KnownFolderKind::Downloads
        );
        s.reset_quick_access();
        assert!(s.move_quick_access(KnownFolderKind::Documents, -1, &available));

        let ordered: Vec<KnownFolderKind> = s
            .ordered_quick_access(&available)
            .into_iter()
            .map(|f| f.kind)
            .collect();
        assert_eq!(
            ordered,
            vec![
                KnownFolderKind::Desktop,
                KnownFolderKind::Documents,
                KnownFolderKind::Downloads,
            ]
        );

        s.reset_quick_access();
        assert!(!s.has_custom_quick_access(&available));
    }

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
        settings.pin_folder(PathBuf::from(r"X:\TExplorer"));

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

    #[test]
    fn theme_preset_orders_files_before_obsidian() {
        assert_eq!(ThemePreset::default(), ThemePreset::FilesSystem);
        assert_eq!(ThemePreset::ALL[0], ThemePreset::FilesSystem);
        assert_eq!(ThemePreset::ALL[1], ThemePreset::FilesDark);
        assert_eq!(ThemePreset::ALL[2], ThemePreset::FilesLight);
        assert_eq!(ThemePreset::ALL[3], ThemePreset::ObsidianDark);

        assert_eq!(AccentPreset::default(), AccentPreset::FilesBlue);
        assert_eq!(AccentPreset::ALL[0], AccentPreset::FilesBlue);
    }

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

    #[test]
    fn reorders_pinned_folders_and_hides_sidebar_p2p_row_by_default() {
        let mut s = AppSettings::default();
        assert!(!s.show_sidebar_p2p_row);
        assert!(s.win_e_new_window);
        assert!(s.should_win_e_open_new_window());

        s.win_e_new_window = false;
        assert!(!s.should_win_e_open_new_window());
        s.show_tabs = false;
        assert!(s.should_win_e_open_new_window());

        let a = PathBuf::from(r"C:\Alpha");
        let b = PathBuf::from(r"C:\Beta");
        let c = PathBuf::from(r"C:\Gamma");
        s.pin_folder(a.clone());
        s.pin_folder(b.clone());
        s.pin_folder(c.clone());

        assert!(s.reorder_pinned_folder(&c, &a));
        assert_eq!(s.pinned_folders, vec![c.clone(), a.clone(), b.clone()]);
        assert!(!s.reorder_pinned_folder(&a, &a));
    }
}
