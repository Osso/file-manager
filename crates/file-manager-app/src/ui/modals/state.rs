//! Modal state and settings navigation categories.

use super::*;

/// Active navigation section in the left rail of the Settings modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsCategory {
    #[default]
    Appearance,
    Interface,
    Search,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    Windows,
}

impl SettingsCategory {
    #[cfg(target_os = "windows")]
    pub const ALL: &'static [Self] = &[
        Self::Appearance,
        Self::Interface,
        Self::Search,
        Self::Windows,
    ];

    #[cfg(not(target_os = "windows"))]
    pub const ALL: &'static [Self] = &[Self::Appearance, Self::Interface, Self::Search];

    pub fn id(self) -> &'static str {
        match self {
            Self::Appearance => "set-cat-appearance",
            Self::Interface => "set-cat-interface",
            Self::Search => "set-cat-search",
            Self::Windows => "set-cat-windows",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Interface => "Interface & Sidebar",
            Self::Search => "Search & Indexing",
            Self::Windows => "Windows Integration",
        }
    }

    pub fn icon(self) -> LucideIcon {
        match self {
            Self::Appearance => LucideIcon::Eye,
            Self::Interface => LucideIcon::LayoutList,
            Self::Search => LucideIcon::Search,
            Self::Windows => LucideIcon::Monitor,
        }
    }
}

/// Modal dialog state for Settings and quick file prompts.
#[derive(Clone)]
pub enum ActiveModal {
    Settings,
    TextPrompt {
        title: &'static str,
        confirm_label: &'static str,
        kind: TextPromptKind,
        input: Entity<InputState>,
    },
    ConfirmPermanentDelete {
        side: PaneSide,
        paths: Vec<PathBuf>,
    },
    OpenWithPicker {
        path: PathBuf,
        apps: Vec<DesktopAppEntry>,
    },
    /// Pinned folders with their jump keys (Ctrl+F).
    Favorites,
}

#[derive(Clone)]
pub enum ArchivePasswordRetry {
    BrowsePane(PaneSide),
    Extract {
        archive_path: PathBuf,
        inner_paths: Vec<String>,
        dest_dir: PathBuf,
    },
    Preview,
}

#[derive(Clone)]
pub enum TextPromptKind {
    NewFolder {
        side: PaneSide,
        parent: PathBuf,
    },
    GroupIntoNewFolder {
        side: PaneSide,
        parent: PathBuf,
        sources: Vec<PathBuf>,
    },
    NewFile {
        side: PaneSide,
        parent: PathBuf,
    },
    Rename {
        side: PaneSide,
        target: PathBuf,
    },
    ArchivePassword {
        archive_path: PathBuf,
        retry: ArchivePasswordRetry,
    },
    LuksUnlock {
        device: String,
        label: String,
    },
}

impl TextPromptKind {
    pub fn is_masked(&self) -> bool {
        matches!(self, Self::ArchivePassword { .. } | Self::LuksUnlock { .. })
    }
}
