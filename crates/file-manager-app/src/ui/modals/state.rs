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
        let index = Self::ALL
            .iter()
            .position(|c| *c == self)
            .expect("category in ALL");
        let next = (index as isize + delta).rem_euclid(Self::ALL.len() as isize);
        Self::ALL[next as usize]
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
    OpenWithPicker {
        path: PathBuf,
        apps: Vec<DesktopAppEntry>,
    },
    /// Pinned folders with their jump keys (Ctrl+F).
    Favorites,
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

#[cfg(test)]
mod tests {
    use super::SettingsCategory::*;

    #[test]
    fn settings_categories_step_and_wrap() {
        assert_eq!(Appearance.stepped(1), Interface);
        assert_eq!(Interface.stepped(1), Search);
        assert_eq!(Search.stepped(1), Appearance);
        assert_eq!(Appearance.stepped(-1), Search);
    }
}
