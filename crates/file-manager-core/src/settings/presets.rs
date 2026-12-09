//! Appearance presets and configuration enums.

use pi_theme::colors as pi;
use serde::{Deserialize, Serialize};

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
    /// pi-desktop's "pi Dark" palette (`pi-desktop/assets/theme.json`): neutral greys.
    #[serde(alias = "pi_dark", alias = "pi")]
    PiDark,
}

impl ThemePreset {
    /// Ordered list for Settings UI: Files palettes first, then Obsidian.
    pub const ALL: [Self; 5] = [
        Self::FilesSystem,
        Self::FilesDark,
        Self::FilesLight,
        Self::ObsidianDark,
        Self::PiDark,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::FilesSystem => "System (Files)",
            Self::FilesDark => "Files Dark",
            Self::FilesLight => "Files Light",
            Self::ObsidianDark => "Obsidian Dark",
            Self::PiDark => "pi Dark",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::FilesSystem => "System",
            Self::FilesDark => "Files Dark",
            Self::FilesLight => "Files Light",
            Self::ObsidianDark => "Obsidian",
            Self::PiDark => "pi Dark",
        }
    }

    /// Resolves whether the effective surface palette is dark given the OS preference.
    pub fn resolves_dark(self, system_is_dark: bool) -> bool {
        match self {
            Self::FilesSystem => system_is_dark,
            Self::FilesDark | Self::ObsidianDark | Self::PiDark => true,
            Self::FilesLight => false,
        }
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::FilesSystem => "files_system",
            Self::FilesDark => "files_dark",
            Self::FilesLight => "files_light",
            Self::ObsidianDark => "obsidian_dark",
            Self::PiDark => "pi_dark",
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
    /// pi-desktop's primary blue (`#366FFB`).
    #[serde(alias = "pi_blue")]
    PiBlue,
}

impl AccentPreset {
    /// Ordered list for Settings UI: Files colors first, then Obsidian colors.
    pub const ALL: [Self; 7] = [
        Self::FilesBlue,
        Self::FilesCobalt,
        Self::FilesTeal,
        Self::Emerald,
        Self::Violet,
        Self::Monochrome,
        Self::PiBlue,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::FilesBlue => "Files Blue",
            Self::FilesCobalt => "Files Cobalt",
            Self::FilesTeal => "Files Mint",
            Self::Emerald => "Obsidian Emerald",
            Self::Violet => "Obsidian Violet",
            Self::Monochrome => "Obsidian Mono",
            Self::PiBlue => "pi Blue",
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
            Self::PiBlue => "pi Blue",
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
            (Self::PiBlue, _) => pi::PRIMARY,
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
            (Self::PiBlue, _) => pi::PRIMARY_HOVER,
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
            (Self::PiBlue, _) => pi::PRIMARY_ACTIVE,
        }
    }

    pub fn text_on_accent_hex_for(self, is_dark: bool) -> u32 {
        if is_dark && self != Self::PiBlue {
            0x000000
        } else {
            0xffffff
        }
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::FilesBlue => "files_blue",
            Self::FilesCobalt => "files_cobalt",
            Self::FilesTeal => "files_teal",
            Self::Emerald => "emerald",
            Self::Violet => "violet",
            Self::Monochrome => "monochrome",
            Self::PiBlue => "pi_blue",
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
    /// Frosted Acrylic blur revealing live windows and desktop behind File Manager.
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
                "Clean see-through glass tint over windows behind File Manager without blur."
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

/// Overall interface size: scales text, controls, rows and icons together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceSize {
    Smallest,
    Small,
    #[default]
    Normal,
    Big,
    Biggest,
}

impl InterfaceSize {
    pub const ALL: [Self; 5] = [
        Self::Smallest,
        Self::Small,
        Self::Normal,
        Self::Big,
        Self::Biggest,
    ];

    /// Multiplier applied to the base font size and to fixed control sizes.
    pub fn scale(self) -> f32 {
        match self {
            Self::Smallest => 0.85,
            Self::Small => 0.92,
            Self::Normal => 1.0,
            Self::Big => 1.15,
            Self::Biggest => 1.3,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Smallest => "Smallest",
            Self::Small => "Small",
            Self::Normal => "Normal",
            Self::Big => "Big",
            Self::Biggest => "Biggest",
        }
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::Smallest => "smallest",
            Self::Small => "small",
            Self::Normal => "normal",
            Self::Big => "big",
            Self::Biggest => "biggest",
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
    /// while preserving File Manager's built-in minimalist vector icons for folders.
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
    LinuxWsl,
}

impl SidebarSection {
    /// Default vertical order for left sidebar categories.
    pub const DEFAULT_ORDER: [Self; 4] = [
        Self::QuickAccess,
        Self::Pinned,
        Self::Drives,
        Self::LinuxWsl,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::QuickAccess => "Quick Access",
            Self::Pinned => "Pinned",
            Self::Drives => "Drives",
            Self::LinuxWsl => "Linux / WSL",
        }
    }

    pub fn header_label(self) -> &'static str {
        match self {
            Self::QuickAccess => "QUICK ACCESS",
            Self::Pinned => "PINNED",
            Self::Drives => "DRIVES",
            Self::LinuxWsl => "LINUX / WSL",
        }
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::QuickAccess => "quick_access",
            Self::Pinned => "pinned",
            Self::Drives => "drives",
            Self::LinuxWsl => "linux_wsl",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
