//! Keyboard shortcuts: the actions whose keys Settings can change, and the fixed keys.
//!
//! `config.toml` keeps only the actions that differ from their defaults, under
//! `[keybindings]`. Keys are written as GPUI writes them ("ctrl-shift-n").

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Context as _;
use file_manager_core::{AppSettings, ConfigLoadResult};
use gpui_kit::{App, KeyBinding, Keystroke, NoAction, OperatingSystem, SharedString};
use gpui_widgets::shortcuts::{self, Changes, Shortcuts, glyph};

use crate::ui::workspace::*;
use crate::window_management::ManagedWindow;

mod table;

const WORKSPACE: &str = "FileManagerWorkspace";

/// Keys the file list and the tabs handle themselves, which no action can take.
const FIXED_KEYS: &[(&str, &[&str])] = &[
    ("Cancel or dismiss", &["escape"]),
    (
        "Select tab 1–9",
        &[
            "ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8",
            "ctrl-9",
        ],
    ),
    (
        "Move in the file list",
        &[
            "ctrl-up",
            "ctrl-down",
            "ctrl-left",
            "ctrl-right",
            "ctrl-home",
            "ctrl-end",
            "ctrl-space",
            "ctrl-shift-up",
            "ctrl-shift-down",
            "ctrl-shift-home",
            "ctrl-shift-end",
        ],
    ),
    ("Confirm the file picker", &["ctrl-enter"]),
    ("Switch category", &["ctrl-pageup", "ctrl-pagedown"]),
    ("Open the context menu", &["shift-f10"]),
];

/// Binds every key, with the changes in `config`. Call once, after the toolkit's and the text
/// fields' keys are bound.
pub fn install(
    config: &mut ConfigLoadResult,
    windows: Rc<RefCell<Vec<ManagedWindow>>>,
    cx: &mut App,
) {
    let result = Shortcuts::new(table::table())
        .refuse(refusal)
        .last(fixed_bindings())
        .install_with(
            config.settings.keybindings.clone(),
            move |changes, cx| save(&windows.borrow(), changes, cx),
            cx,
        );
    add_notice(config, result);
}

/// Saves through the window in use, which also tells the others.
fn save(windows: &[ManagedWindow], changes: &Changes, cx: &mut App) -> anyhow::Result<()> {
    let focused = cx.active_window();
    let window = windows
        .iter()
        .max_by_key(|window| Some(window.handle) == focused)
        .context("No window is open")?;
    window
        .workspace
        .update(cx, |ws, cx| ws.save_keybindings(changes.clone(), cx))
}

/// Reads `config.toml` and puts its shortcuts in effect. The notice names those that cannot
/// be used.
pub fn load_settings(cx: &mut App) -> ConfigLoadResult {
    let mut loaded = AppSettings::load_with_diagnostics();
    if loaded.config_file_error().is_none() {
        let result = shortcuts::replace(loaded.settings.keybindings.clone(), cx);
        add_notice(&mut loaded, result);
    }
    loaded
}

fn add_notice(config: &mut ConfigLoadResult, result: anyhow::Result<()>) {
    if let Err(problem) = result {
        config.notice = Some(match config.notice.take() {
            Some(notice) => format!("{notice}; {problem:#}"),
            None => format!("{problem:#}"),
        });
    }
}

/// Why no action can have `key`.
fn refusal(key: &str) -> Option<SharedString> {
    if let Some((name, _)) = FIXED_KEYS.iter().find(|(_, keys)| keys.contains(&key)) {
        return Some(format!("{} is fixed: {name}.", glyph(key)).into());
    }
    let stroke = Keystroke::parse_with_os(key, OperatingSystem::Linux).ok()?;
    types_text(&stroke).then(|| {
        let key = glyph(key);
        format!("{key} types or moves in the list. Add Ctrl, Alt or Super.").into()
    })
}

/// Whether the key belongs to typing and list movement. Function keys, Delete and Insert do not.
fn types_text(stroke: &Keystroke) -> bool {
    let mods = stroke.modifiers;
    let key = stroke.key.as_str();
    let function_key = key
        .strip_prefix('f')
        .is_some_and(|number| number.parse::<u8>().is_ok());
    !(mods.control || mods.alt || mods.platform)
        && !function_key
        && !matches!(key, "delete" | "insert")
}

/// The keys Settings does not change: tab numbers, Escape, the picker's filters, and Tab in
/// inputs and QuickLook.
fn fixed_bindings() -> Vec<KeyBinding> {
    const TAB_KEYS: [&str; 9] = [
        "ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8", "ctrl-9",
    ];
    let workspace = Some(WORKSPACE);
    let mut keys = vec![
        // In a picker with 2+ filters these cycle the filter; elsewhere they pass the key on
        // to the action bound to it (Ctrl+T: a new tab).
        KeyBinding::new("ctrl-t", NextPickerFilter, workspace),
        KeyBinding::new("ctrl-shift-t", PrevPickerFilter, workspace),
        KeyBinding::new("escape", CancelOrDismiss, workspace),
        // Registered after the input defaults, so it wins over their Tab (IndentInline).
        KeyBinding::new("tab", CompleteAddress, Some("AddressBar > Input")),
        KeyBinding::new("tab", ToggleSearchScope, Some("GlobalSearch")),
        // QuickLook has no tab stops: Tab must not move focus to the list behind it, where
        // its keys stop working.
        KeyBinding::new("tab", NoAction, Some("QuickLook")),
        KeyBinding::new("shift-tab", NoAction, Some("QuickLook")),
        KeyBinding::new("right", AcceptAddressSuggestion, Some("AddressBar > Input")),
        KeyBinding::new("end", AcceptAddressSuggestion, Some("AddressBar > Input")),
    ];
    keys.extend(
        TAB_KEYS
            .into_iter()
            .zip(1..)
            .map(|(key, n)| KeyBinding::new(key, SelectTabNumber(n), workspace)),
    );
    keys
}

/// The key a menu row or palette command shows.
#[derive(Clone, Copy)]
pub enum KeyHint {
    Fixed(&'static str),
    /// The one the action with this id has now.
    Of(&'static str),
}

impl KeyHint {
    pub fn text(self, cx: &App) -> Option<SharedString> {
        match self {
            Self::Fixed(key) => Some(key.into()),
            Self::Of(id) => hint(id, cx),
        }
    }
}

/// The first key of the action now, as menus and tooltips show it.
pub fn hint(id: &str, cx: &App) -> Option<SharedString> {
    Some(shortcuts::hint(id, cx)).filter(|key| !key.is_empty())
}

/// `text` with the action's key after it: "New Tab (Ctrl+T)".
pub fn with_hint(text: &str, id: &str, cx: &App) -> SharedString {
    match hint(id, cx) {
        Some(key) => format!("{text} ({key})").into(),
        None => text.to_owned().into(),
    }
}

#[cfg(test)]
mod tests;
