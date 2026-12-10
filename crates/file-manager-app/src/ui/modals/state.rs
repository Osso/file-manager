//! Modal state and settings navigation categories.

use super::*;

/// Active navigation section in the left rail of the Settings modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsCategory {
    #[default]
    Appearance,
    Interface,
    Search,
}

impl SettingsCategory {
    pub const ALL: &'static [Self] = &[Self::Appearance, Self::Interface, Self::Search];

    /// The category `delta` places away in `ALL`, wrapping around.
    pub fn stepped(self, delta: isize) -> Self {
        crate::ui::step_wrapping(Self::ALL, self, delta)
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Appearance => "set-cat-appearance",
            Self::Interface => "set-cat-interface",
            Self::Search => "set-cat-search",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Interface => "Interface & Sidebar",
            Self::Search => "Search & Indexing",
        }
    }

    pub fn icon(self) -> LucideIcon {
        match self {
            Self::Appearance => LucideIcon::Eye,
            Self::Interface => LucideIcon::LayoutList,
            Self::Search => LucideIcon::Search,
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
        paths: Vec<PathBuf>,
    },
    /// Save picker: the chosen name exists in the folder.
    ConfirmReplace {
        path: PathBuf,
    },
    OpenWithPicker {
        path: PathBuf,
        apps: Vec<DesktopAppEntry>,
        /// The app ↑ / ↓ highlight and Enter launches.
        cursor: usize,
        scroll: ScrollHandle,
    },
    /// Pinned folders with their jump keys (Ctrl+F).
    Favorites {
        /// The folder ↑ / ↓ highlight; Enter opens it, Delete unpins it, Alt+↑ / ↓ moves it.
        cursor: usize,
        scroll: ScrollHandle,
    },
}

#[derive(Clone)]
pub enum ArchivePasswordRetry {
    BrowsePane,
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
        parent: PathBuf,
    },
    GroupIntoNewFolder {
        parent: PathBuf,
        sources: Vec<PathBuf>,
    },
    NewFile {
        parent: PathBuf,
    },
    Rename {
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
