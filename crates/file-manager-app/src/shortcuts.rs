//! Keyboard shortcuts: the actions whose keys Settings can change, and the fixed keys.
//!
//! `config.toml` keeps only the actions that differ from their defaults, under
//! `[keybindings]`. Keys are written as GPUI writes them ("ctrl-shift-n").

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use file_manager_core::{AppSettings, ConfigLoadResult};
use gpui_kit::{
    Action, App, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, NoAction,
    OperatingSystem, SharedString,
};

use crate::ui::workspace::*;

mod table;
pub use table::{Section, Shortcut, TABLE};

/// Keys by action id, for the actions that differ from their defaults.
pub type Overrides = BTreeMap<String, Vec<String>>;

const OS: OperatingSystem = OperatingSystem::Linux;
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

thread_local! {
    /// The overrides in effect, read by everything that shows a key on the GPUI thread.
    static CURRENT: RefCell<Overrides> = RefCell::default();
}

/// The bindings of the GPUI components, kept because a rebind clears the whole keymap.
struct ComponentBindings(Vec<KeyBinding>);

impl Global for ComponentBindings {}

/// Remembers the component bindings. Call once, after `gpui_kit::init` and before [`apply`].
pub fn init(cx: &mut App) {
    let bindings = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(ComponentBindings(bindings));
}

/// Binds every key again with `overrides`.
pub fn apply(overrides: &Overrides, cx: &mut App) {
    CURRENT.with_borrow_mut(|current| current.clone_from(overrides));
    let changeable = changeable_bindings(overrides, cx);
    let components = cx.global::<ComponentBindings>().0.clone();
    cx.clear_key_bindings();
    cx.bind_keys(components);
    cx.bind_keys(changeable);
    // Later bindings win, so these come last.
    cx.bind_keys(fixed_bindings());
}

/// Reads `config.toml`, leaving out (and naming) the shortcuts that cannot be used.
pub fn load_settings() -> ConfigLoadResult {
    let mut loaded = AppSettings::load_with_diagnostics();
    let (valid, problems) = checked(&loaded.settings.keybindings);
    loaded.settings.keybindings = valid;
    if !problems.is_empty() {
        let ignored = format!("ignored keybindings: {}", problems.join(", "));
        loaded.notice = Some(match loaded.notice.take() {
            Some(notice) => format!("{notice}; {ignored}"),
            None => ignored,
        });
    }
    loaded
}

pub fn find(id: &str) -> Option<&'static Shortcut> {
    TABLE.iter().find(|shortcut| shortcut.id == id)
}

/// The action's keys with `overrides`.
pub fn keys_in(overrides: &Overrides, shortcut: &Shortcut) -> Vec<String> {
    overrides
        .get(shortcut.id)
        .cloned()
        .unwrap_or_else(|| shortcut.default_keys())
}

/// The other actions that have one of `keys` now.
pub fn users_of(overrides: &Overrides, keys: &[String], except: &str) -> Vec<&'static Shortcut> {
    TABLE
        .iter()
        .filter(|s| s.id != except && keys_in(overrides, s).iter().any(|k| keys.contains(k)))
        .collect()
}

/// `overrides` with `keys` given to `shortcut` and taken from every other action.
pub fn assign(overrides: &Overrides, shortcut: &Shortcut, keys: Vec<String>) -> Overrides {
    let mut next = overrides.clone();
    for loser in users_of(overrides, &keys, shortcut.id) {
        let mut left = keys_in(overrides, loser);
        left.retain(|key| !keys.contains(key));
        set_keys(&mut next, loser, left);
    }
    set_keys(&mut next, shortcut, keys);
    next
}

/// Keeps `keys` only when they differ from the defaults.
fn set_keys(overrides: &mut Overrides, shortcut: &Shortcut, keys: Vec<String>) {
    if keys == shortcut.default_keys() {
        overrides.remove(shortcut.id);
    } else {
        overrides.insert(shortcut.id.to_owned(), keys);
    }
}

/// `key` in GPUI's spelling, or why no action can have it.
pub fn check_key(key: &str) -> Result<String, String> {
    let stroke = Keystroke::parse_with_os(key, OS).map_err(|_| format!("{key:?} is not a key"))?;
    let key = stroke.unparse(OS);
    if let Some((name, _)) = FIXED_KEYS.iter().find(|(_, keys)| keys.contains(&&*key)) {
        return Err(format!("{} is fixed: {name}", display(&key)));
    }
    if types_text(&stroke) {
        return Err(format!(
            "{} needs Ctrl, Alt or Super: without it, it types or moves in the list",
            display(&key)
        ));
    }
    Ok(key)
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

/// The usable part of the overrides in `config.toml`, and what was left out. A key set there
/// leaves the action that has it by default.
fn checked(raw: &Overrides) -> (Overrides, Vec<String>) {
    let mut valid = Overrides::new();
    let mut problems = Vec::new();
    for (id, keys) in raw {
        let Some(shortcut) = find(id) else {
            problems.push(format!("{id} is not an action"));
            continue;
        };
        let mut kept = Vec::new();
        for key in keys {
            match check_key(key) {
                Err(why) => problems.push(format!("{id}: {why}")),
                Ok(key) if valid.values().any(|taken| taken.contains(&key)) => {
                    problems.push(format!("{id}: {} is set twice", display(&key)));
                }
                Ok(key) => kept.push(key),
            }
        }
        if keys.is_empty() || !kept.is_empty() {
            valid.insert(shortcut.id.to_owned(), kept);
        }
    }
    for shortcut in TABLE.iter().filter(|s| !raw.contains_key(s.id)) {
        let mut left = shortcut.default_keys();
        left.retain(|key| !valid.values().any(|taken| taken.contains(key)));
        set_keys(&mut valid, shortcut, left);
    }
    (valid, problems)
}

fn changeable_bindings(overrides: &Overrides, cx: &App) -> Vec<KeyBinding> {
    let context = KeyBindingContextPredicate::parse(WORKSPACE)
        .map(Rc::new)
        .expect("the workspace context is valid");
    TABLE
        .iter()
        .flat_map(|s| keys_in(overrides, s).into_iter().map(move |key| (s, key)))
        .map(|(s, key)| {
            KeyBinding::load(&key, (s.action)(), Some(context.clone()), false, None, cx)
                .expect("keys are checked when they are loaded or typed")
        })
        .collect()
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

/// The first key of the action now, as menus and tooltips show it.
pub fn hint(id: &str) -> Option<SharedString> {
    let shortcut = find(id)?;
    let keys = CURRENT.with_borrow(|current| keys_in(current, shortcut));
    keys.first().map(|key| display(key).into())
}

/// `text` with the action's key after it: "New Tab (Ctrl+T)".
pub fn with_hint(text: &str, id: &str) -> SharedString {
    match hint(id) {
        Some(key) => format!("{text} ({key})").into(),
        None => text.to_owned().into(),
    }
}

/// The key a press gives, or `None` for a modifier pressed alone.
pub fn typed_key(stroke: &Keystroke) -> Option<String> {
    let modifier = matches!(
        stroke.key.as_str(),
        "" | "shift" | "control" | "alt" | "platform" | "function"
    );
    (!modifier).then(|| stroke.unparse(OS))
}

/// "ctrl-shift-n" as "Ctrl+Shift+N".
pub fn display(key: &str) -> String {
    let Ok(stroke) = Keystroke::parse_with_os(key, OS) else {
        return key.to_owned();
    };
    let mods = stroke.modifiers;
    let mut parts: Vec<String> = [
        (mods.control, "Ctrl"),
        (mods.alt, "Alt"),
        (mods.shift, "Shift"),
        (mods.platform, "Super"),
    ]
    .into_iter()
    .filter(|(held, _)| *held)
    .map(|(_, name)| name.to_owned())
    .collect();
    parts.push(match stroke.key.as_str() {
        "delete" => "Del".to_owned(),
        "escape" => "Esc".to_owned(),
        "pageup" => "PgUp".to_owned(),
        "pagedown" => "PgDn".to_owned(),
        name => {
            let mut chars = name.chars();
            chars
                .next()
                .into_iter()
                .flat_map(char::to_uppercase)
                .chain(chars)
                .collect()
        }
    });
    parts.join("+")
}

pub(crate) fn boxed<A: Action + Default>() -> Box<dyn Action> {
    Box::new(A::default())
}

#[cfg(test)]
mod tests;
