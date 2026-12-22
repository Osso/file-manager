use super::*;

#[test]
fn every_default_is_a_usable_key_of_one_action() {
    let mut seen = std::collections::HashSet::new();
    for shortcut in table::table() {
        for key in shortcut.defaults {
            assert_eq!(refusal(key), None, "{}", shortcut.id);
            assert!(seen.insert(*key), "{key} is a default twice");
        }
    }
}

#[test]
fn typing_keys_and_fixed_keys_are_refused() {
    for key in ["a", "shift-a", "space", "enter", "down", "escape", "ctrl-1"] {
        assert!(refusal(key).is_some(), "{key}");
    }
    for key in ["f7", "shift-delete", "insert", "alt-a", "ctrl-shift-g"] {
        assert_eq!(refusal(key), None);
    }
}
