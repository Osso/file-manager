//! Changing keyboard shortcuts in Settings: typing a key, and the questions about it.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::Keystroke;

use super::*;
use crate::shortcuts::{self, Overrides, Shortcut, TABLE};

/// The Keybindings category of Settings.
pub struct KeybindingsState {
    pub search: Entity<InputState>,
    /// The action whose new key is being typed. The interceptor takes every key meanwhile.
    recording: Option<(&'static str, Subscription)>,
    pub question: Option<KeybindingQuestion>,
    /// Why the key typed for an action was refused.
    pub refusal: Option<(&'static str, String)>,
    /// The keys field of each action, in the order of `TABLE`.
    rows: Vec<FocusHandle>,
    /// Set when a keys field gets the focus: it scrolls into view once.
    pub reveal: Rc<Cell<bool>>,
    _subs: Vec<Subscription>,
}

/// A change that waits for a confirmation.
pub enum KeybindingQuestion {
    /// `keys` go to the action `id`, but other actions have them.
    Take {
        id: &'static str,
        keys: Vec<String>,
    },
    ResetAll,
}

impl KeybindingsState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a shortcut..."));
        let reveal = Rc::new(Cell::new(false));
        let rows: Vec<_> = TABLE
            .iter()
            .map(|_| cx.focus_handle().tab_stop(true))
            .collect();
        let mut subs = vec![cx.observe(&search, |_, _, cx| cx.notify())];
        subs.extend(rows.iter().map(|row| {
            let reveal = reveal.clone();
            cx.on_focus(row, window, move |_, _, cx| {
                reveal.set(true);
                cx.notify();
            })
        }));
        Self {
            search,
            recording: None,
            question: None,
            refusal: None,
            rows,
            reveal,
            _subs: subs,
        }
    }

    pub fn is_recording(&self, id: &str) -> bool {
        self.recording.as_ref().is_some_and(|(r, _)| *r == id)
    }

    /// The focus of the action's keys field.
    pub fn row_focus(&self, id: &str) -> Option<&FocusHandle> {
        let index = TABLE.iter().position(|s| s.id == id)?;
        self.rows.get(index)
    }

    /// Ends typing a key and drops the question or refusal shown.
    pub(super) fn clear_prompts(&mut self) {
        self.recording = None;
        self.question = None;
        self.refusal = None;
    }
}

impl Workspace {
    fn shows_keybindings(&self) -> bool {
        matches!(self.active_modal, Some(ActiveModal::Settings))
            && self.settings_category == SettingsCategory::Keybindings
            && self.conflict_queue.is_empty()
    }

    /// The next key pressed in this window becomes the action's key.
    pub fn record_keybinding(
        &mut self,
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keybindings.clear_prompts();
        let workspace = cx.weak_entity();
        let own_window = window.window_handle();
        let capture = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != own_window {
                return;
            }
            let taken = workspace.update(cx, |this, cx| this.take_typed_key(&event.keystroke, cx));
            if taken.unwrap_or(false) {
                cx.stop_propagation();
            }
        });
        self.keybindings.recording = Some((id, capture));
        cx.notify();
    }

    pub fn stop_recording_keybinding(&mut self, cx: &mut Context<Self>) {
        self.keybindings.recording = None;
        cx.notify();
    }

    /// Whether the key was typed for a shortcut; Escape ends typing without a change.
    fn take_typed_key(&mut self, stroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        if !self.shows_keybindings() {
            self.keybindings.recording = None;
            return false;
        }
        let Some(key) = shortcuts::typed_key(stroke) else {
            return true;
        };
        let Some((id, _)) = self.keybindings.recording.take() else {
            return false;
        };
        if key != "escape" {
            match shortcuts::check_key(&key) {
                Ok(key) => self.give_keys(id, vec![key], cx),
                Err(why) => self.keybindings.refusal = Some((id, why)),
            }
        }
        cx.notify();
        true
    }

    /// Gives `keys` to the action, asking first when another action has one of them.
    fn give_keys(&mut self, id: &'static str, keys: Vec<String>, cx: &mut Context<Self>) {
        if shortcuts::users_of(&self.settings.keybindings, &keys, id).is_empty() {
            self.assign_keys(id, keys, cx);
        } else {
            self.keybindings.question = Some(KeybindingQuestion::Take { id, keys });
            cx.notify();
        }
    }

    fn assign_keys(&mut self, id: &str, keys: Vec<String>, cx: &mut Context<Self>) {
        if let Some(shortcut) = shortcuts::find(id) {
            let next = shortcuts::assign(&self.settings.keybindings, shortcut, keys);
            self.save_keybindings(next, cx);
        }
    }

    fn save_keybindings(&mut self, next: Overrides, cx: &mut Context<Self>) {
        self.settings.keybindings = next;
        if self.save_settings(cx) {
            shortcuts::apply(&self.settings.keybindings, cx);
        }
        cx.notify();
    }

    pub fn reset_keybinding(
        &mut self,
        shortcut: &'static Shortcut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keybindings.clear_prompts();
        self.give_keys(shortcut.id, shortcut.default_keys(), cx);
        self.focus_keybinding(shortcut.id, window, cx);
    }

    pub fn ask_reset_keybindings(&mut self, cx: &mut Context<Self>) {
        self.keybindings.clear_prompts();
        self.keybindings.question = Some(KeybindingQuestion::ResetAll);
        cx.notify();
    }

    /// Answers the question shown; its buttons go away, so the action's field takes the focus.
    pub fn answer_keybinding_question(
        &mut self,
        confirmed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.keybindings.question.take() {
            Some(KeybindingQuestion::Take { id, keys }) => {
                if confirmed {
                    self.assign_keys(id, keys, cx);
                }
                self.focus_keybinding(id, window, cx);
            }
            Some(KeybindingQuestion::ResetAll) if confirmed => {
                self.save_keybindings(Overrides::new(), cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn focus_keybinding(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.keybindings.row_focus(id) {
            focus.focus(window, cx);
        }
    }

    /// Escape: closes the question before Settings. Whether there was one.
    pub(super) fn dismiss_keybinding_question(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let asked = self.shows_keybindings() && self.keybindings.question.is_some();
        if asked {
            self.answer_keybinding_question(false, window, cx);
        }
        asked
    }
}
