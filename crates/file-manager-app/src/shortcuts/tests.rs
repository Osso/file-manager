use super::*;

fn overrides(entries: &[(&str, &[&str])]) -> Overrides {
    entries
        .iter()
        .map(|(id, keys)| (id.to_string(), keys.iter().map(|k| k.to_string()).collect()))
        .collect()
}

fn keys(overrides: &Overrides, id: &str) -> Vec<String> {
    keys_in(overrides, find(id).unwrap())
}

#[test]
fn every_default_is_a_usable_key_of_one_action() {
    let mut seen = std::collections::HashSet::new();
    for shortcut in TABLE {
        for key in shortcut.default_keys() {
            assert_eq!(check_key(&key), Ok(key.clone()), "{}", shortcut.id);
            assert!(seen.insert(key.clone()), "{key} is a default twice");
        }
    }
}

#[test]
fn an_assigned_key_leaves_its_old_action_and_a_reset_takes_it_back() {
    let favorites = find("favorites").unwrap();
    let rename = find("rename").unwrap();
    let moved = assign(&Overrides::new(), rename, vec!["ctrl-f".into()]);
    assert_eq!(
        moved,
        overrides(&[("favorites", &[]), ("rename", &["ctrl-f"])])
    );

    let back = assign(&moved, favorites, favorites.default_keys());
    assert_eq!(keys(&back, "favorites"), ["ctrl-f"]);
    assert_eq!(back, overrides(&[("rename", &[])]));

    let all = assign(&back, rename, rename.default_keys());
    assert_eq!(all, Overrides::new(), "defaults are not saved");
}

#[test]
fn losing_one_of_two_keys_keeps_the_other() {
    let next = assign(
        &Overrides::new(),
        find("favorites").unwrap(),
        vec!["ctrl-r".into()],
    );
    assert_eq!(keys(&next, "refresh"), ["f5"]);
}

#[test]
fn typing_keys_and_fixed_keys_are_refused() {
    for key in ["a", "shift-a", "space", "enter", "down", "escape", "ctrl-1"] {
        assert!(check_key(key).is_err(), "{key}");
    }
    for key in ["f7", "shift-delete", "insert", "alt-a", "ctrl-shift-g"] {
        assert_eq!(check_key(key), Ok(key.to_owned()));
    }
}

#[test]
fn config_keys_take_defaults_and_bad_entries_are_named() {
    let (valid, problems) = checked(&overrides(&[
        ("fly", &["ctrl-g"]),
        ("new_folder", &["ctrl-f"]),
        ("rename", &["ctrl-f", "f6"]),
        ("undo", &["z"]),
    ]));
    assert_eq!(keys(&valid, "new_folder"), ["ctrl-f"]);
    assert_eq!(keys(&valid, "favorites"), Vec::<String>::new());
    assert_eq!(keys(&valid, "rename"), ["f6"]);
    assert_eq!(
        keys(&valid, "undo"),
        ["ctrl-z"],
        "a bad key keeps the default"
    );
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert_eq!(
        checked(&valid),
        (valid.clone(), Vec::new()),
        "stable once read"
    );
}

#[test]
fn keys_are_shown_as_the_menus_write_them() {
    for (key, shown) in [
        ("ctrl-shift-n", "Ctrl+Shift+N"),
        ("alt-left", "Alt+Left"),
        ("shift-delete", "Shift+Del"),
        ("ctrl-,", "Ctrl+,"),
        ("f5", "F5"),
    ] {
        assert_eq!(display(key), shown);
    }
}
