//! Every action whose keys Settings can change, in the order it lists them.

use gpui_kit::Action;

use super::boxed;
use crate::ui::workspace::*;

/// Where Settings lists an action.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Navigation,
    Tabs,
    Files,
    App,
}

impl Section {
    pub const ALL: [Self; 4] = [Self::Navigation, Self::Tabs, Self::Files, Self::App];

    pub fn title(self) -> &'static str {
        match self {
            Self::Navigation => "Navigation",
            Self::Tabs => "Tabs",
            Self::Files => "Files",
            Self::App => "Application",
        }
    }
}

/// An action whose keys can be changed.
pub struct Shortcut {
    /// Its name under `[keybindings]` in `config.toml`.
    pub id: &'static str,
    pub section: Section,
    pub name: &'static str,
    defaults: &'static [&'static str],
    pub(super) action: fn() -> Box<dyn Action>,
}

impl Shortcut {
    pub fn default_keys(&self) -> Vec<String> {
        self.defaults.iter().map(|key| key.to_string()).collect()
    }
}

const fn s(
    id: &'static str,
    section: Section,
    name: &'static str,
    defaults: &'static [&'static str],
    action: fn() -> Box<dyn Action>,
) -> Shortcut {
    Shortcut {
        id,
        section,
        name,
        defaults,
        action,
    }
}

use Section::{App, Files, Navigation, Tabs};

#[rustfmt::skip]
pub static TABLE: &[Shortcut] = &[
    s("favorites", Navigation, "Open Favorites", &["ctrl-f"], boxed::<OpenFavorites>),
    s("back", Navigation, "Back", &["alt-left"], boxed::<GoBack>),
    s("forward", Navigation, "Forward", &["alt-right"], boxed::<GoForward>),
    s("up", Navigation, "Parent Folder", &["alt-up"], boxed::<GoUp>),
    s("edit_address", Navigation, "Edit Address", &["ctrl-l", "alt-d"], boxed::<FocusAddressBar>),
    s("refresh", Navigation, "Refresh", &["f5", "ctrl-r"], boxed::<RefreshPane>),
    s("global_search", Navigation, "Global Search", &["ctrl-k"], boxed::<OpenGlobalSearch>),
    s("new_tab", Tabs, "New Tab", &["ctrl-t"], boxed::<NewTab>),
    s("close_tab", Tabs, "Close Tab", &["ctrl-w"], boxed::<CloseTab>),
    s("next_tab", Tabs, "Next Tab", &["ctrl-tab"], boxed::<NextTab>),
    s("previous_tab", Tabs, "Previous Tab", &["ctrl-shift-tab"], boxed::<PrevTab>),
    s("select_all", Files, "Select All", &["ctrl-a"], boxed::<SelectAllItems>),
    s("copy", Files, "Copy", &["ctrl-c"], boxed::<CopySelected>),
    s("cut", Files, "Cut", &["ctrl-x"], boxed::<CutSelected>),
    s("paste", Files, "Paste", &["ctrl-v"], boxed::<PasteItems>),
    s("undo", Files, "Undo", &["ctrl-z"], boxed::<UndoActionCmd>),
    s("redo", Files, "Redo", &["ctrl-y", "ctrl-shift-z"], boxed::<RedoActionCmd>),
    s("new_folder", Files, "New Folder", &["ctrl-shift-n"], boxed::<CreateNewFolder>),
    s("rename", Files, "Rename", &["f2"], boxed::<RenameSelected>),
    s("bulk_rename", Files, "Bulk Rename", &["ctrl-shift-r"], boxed::<OpenBulkRename>),
    s("open_with", Files, "Open With", &["alt-enter"], boxed::<OpenWithSelected>),
    s("trash", Files, "Move to Trash", &["delete"], boxed::<DeleteToTrash>),
    s("delete_permanently", Files, "Delete Permanently", &["shift-delete"], boxed::<DeletePermanent>),
    s("command_palette", App, "Command Palette", &["ctrl-shift-p"], boxed::<OpenCommandPalette>),
    s("toggle_sidebar", App, "Toggle Sidebar", &["ctrl-b"], boxed::<ToggleSidebar>),
    s("toggle_hidden", App, "Toggle Hidden Files", &["ctrl-h"], boxed::<ToggleHiddenFiles>),
    s("transfers", App, "Focus Transfers", &["ctrl-j"], boxed::<FocusTransfers>),
    s("settings", App, "Open Settings", &["ctrl-,"], boxed::<OpenSettings>),
    s("quit", App, "Quit", &["ctrl-q"], boxed::<Quit>),
];
