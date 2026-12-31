//! Every action whose keys Settings can change, in the order it lists them.

use gpui_kit::Action;
use gpui_widgets::shortcuts::Shortcut;

use super::WORKSPACE;
use crate::ui::workspace::*;

const NAVIGATION: &str = "Navigation";
const TABS: &str = "Tabs";
const FILES: &str = "Files";
const APP: &str = "Application";

fn s(
    id: &'static str,
    group: &'static str,
    label: &'static str,
    defaults: &'static [&'static str],
    action: fn() -> Box<dyn Action>,
) -> Shortcut {
    Shortcut {
        id,
        group: group.into(),
        label: label.into(),
        defaults,
        contexts: &[WORKSPACE],
        action,
    }
}

fn boxed<A: Action + Default>() -> Box<dyn Action> {
    Box::new(A::default())
}

#[rustfmt::skip]
pub(super) fn table() -> Vec<Shortcut> {
    vec![
        s("favorites", NAVIGATION, "Open Favorites", &["ctrl-f"], boxed::<OpenFavorites>),
        s("back", NAVIGATION, "Back", &["alt-left"], boxed::<GoBack>),
        s("forward", NAVIGATION, "Forward", &["alt-right"], boxed::<GoForward>),
        s("up", NAVIGATION, "Parent Folder", &["alt-up"], boxed::<GoUp>),
        s("previous_sidebar_row", NAVIGATION, "Previous Sidebar Row", &["ctrl-pageup"], boxed::<PreviousSidebarRow>),
        s("next_sidebar_row", NAVIGATION, "Next Sidebar Row", &["ctrl-pagedown"], boxed::<NextSidebarRow>),
        s("edit_address", NAVIGATION, "Edit Address", &["ctrl-l", "alt-d"], boxed::<FocusAddressBar>),
        s("refresh", NAVIGATION, "Refresh", &["f5", "ctrl-r"], boxed::<RefreshPane>),
        s("global_search", NAVIGATION, "Global Search", &["ctrl-k"], boxed::<OpenGlobalSearch>),
        s("new_tab", TABS, "New Tab", &["ctrl-t"], boxed::<NewTab>),
        s("close_tab", TABS, "Close Tab", &["ctrl-w"], boxed::<CloseTab>),
        s("next_tab", TABS, "Next Tab", &["ctrl-tab"], boxed::<NextTab>),
        s("previous_tab", TABS, "Previous Tab", &["ctrl-shift-tab"], boxed::<PrevTab>),
        s("select_all", FILES, "Select All", &["ctrl-a"], boxed::<SelectAllItems>),
        s("copy", FILES, "Copy", &["ctrl-c"], boxed::<CopySelected>),
        s("cut", FILES, "Cut", &["ctrl-x"], boxed::<CutSelected>),
        s("paste", FILES, "Paste", &["ctrl-v"], boxed::<PasteItems>),
        s("undo", FILES, "Undo", &["ctrl-z"], boxed::<UndoActionCmd>),
        s("redo", FILES, "Redo", &["ctrl-y", "ctrl-shift-z"], boxed::<RedoActionCmd>),
        s("new_folder", FILES, "New Folder", &["ctrl-shift-n"], boxed::<CreateNewFolder>),
        s("rename", FILES, "Rename", &["f2"], boxed::<RenameSelected>),
        s("bulk_rename", FILES, "Bulk Rename", &["ctrl-shift-r"], boxed::<OpenBulkRename>),
        s("open_with", FILES, "Open With", &["alt-enter"], boxed::<OpenWithSelected>),
        s("trash", FILES, "Move to Trash", &["delete"], boxed::<DeleteToTrash>),
        s("delete_permanently", FILES, "Delete Permanently", &["shift-delete"], boxed::<DeletePermanent>),
        s("command_palette", APP, "Command Palette", &["ctrl-shift-p"], boxed::<OpenCommandPalette>),
        s("toggle_sidebar", APP, "Toggle Sidebar", &["ctrl-b"], boxed::<ToggleSidebar>),
        s("toggle_hidden", APP, "Toggle Hidden Files", &["ctrl-h"], boxed::<ToggleHiddenFiles>),
        s("transfers", APP, "Focus Transfers", &["ctrl-j"], boxed::<FocusTransfers>),
        s("settings", APP, "Open Settings", &["ctrl-,"], boxed::<OpenSettings>),
        s("quit", APP, "Quit", &["ctrl-q"], boxed::<Quit>),
    ]
}
