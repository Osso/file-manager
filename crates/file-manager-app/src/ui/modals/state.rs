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
    /// Read-only facts about one folder: its path, type, size, times and permissions.
    Properties {
        path: PathBuf,
    },
    /// Quitting (the whole application, or this window) while `running` transfers go.
    ConfirmQuitTransfers {
        running: usize,
        scope: crate::ui::workspace::QuitScope,
        /// Dialog this prompt replaced, restored when the prompt is dismissed.
        interrupted: Option<Box<ActiveModal>>,
    },
    /// Unmounting or ejecting a drive that `count` still-running jobs use: cancel them
    /// first, or keep them (and the drive) running.
    ConfirmUnmountJobs {
        mount_point: PathBuf,
        eject: bool,
        count: usize,
    },
}

impl ActiveModal {
    /// Repeated quit requests update the question without stacking another one.
    pub(crate) fn quit_prompt(
        running: usize,
        scope: crate::ui::workspace::QuitScope,
        previous: Option<Self>,
    ) -> Self {
        let interrupted = match previous {
            Some(Self::ConfirmQuitTransfers { interrupted, .. }) => interrupted,
            dialog => dialog.map(Box::new),
        };
        Self::ConfirmQuitTransfers {
            running,
            scope,
            interrupted,
        }
    }

    /// Dialog to restore after dismissing a quit prompt, if this is one.
    pub(crate) fn dismiss_quit(self) -> Option<Self> {
        match self {
            Self::ConfirmQuitTransfers { interrupted, .. } => interrupted.map(|dialog| *dialog),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub enum ArchivePasswordRetry {
    BrowsePane,
    Extract {
        archive_path: PathBuf,
        inner_paths: Vec<file_manager_core::ArchivePath>,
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
    /// Whether the item to rename, or the folder to create in, is gone (deleted or moved
    /// since the prompt opened): no other name can make the prompt succeed.
    pub fn subject_is_gone(&self) -> bool {
        match self {
            Self::Rename { target } => target.symlink_metadata().is_err(),
            Self::NewFolder { parent }
            | Self::NewFile { parent }
            | Self::GroupIntoNewFolder { parent, .. } => !parent.is_dir(),
            Self::ArchivePassword { .. } | Self::LuksUnlock { .. } => false,
        }
    }

    pub fn is_masked(&self) -> bool {
        matches!(self, Self::ArchivePassword { .. } | Self::LuksUnlock { .. })
    }

    /// The line under the prompt's title, for the prompts that have one.
    pub fn subtitle(&self) -> Option<String> {
        match self {
            Self::GroupIntoNewFolder { sources, .. } => Some(match sources.len() {
                1 => "Create a new folder and move 1 selected item into it.".to_string(),
                n => format!("Create a new folder and move {n} selected items into it."),
            }),
            Self::ArchivePassword { archive_path, .. } => {
                let name = archive_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| archive_path.display().to_string());
                Some(format!("Enter the password to unlock \"{name}\"."))
            }
            Self::LuksUnlock { device, label } => Some(format!(
                "Enter LUKS passphrase to unlock and mount \"{label}\" ({device})."
            )),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::workspace::QuitScope;

    #[test]
    fn repeated_quit_prompt_restores_original_dialog_on_dismissal() {
        let first = ActiveModal::quit_prompt(1, QuitScope::Window, Some(ActiveModal::Settings));
        let second = ActiveModal::quit_prompt(3, QuitScope::App, Some(first));

        assert!(matches!(
            second,
            ActiveModal::ConfirmQuitTransfers {
                running: 3,
                scope: QuitScope::App,
                ..
            }
        ));
        assert!(matches!(second.dismiss_quit(), Some(ActiveModal::Settings)));
    }
}
