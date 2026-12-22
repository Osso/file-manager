//! Render TOML settings while preserving document comments and layout.

use super::{format_hex_color, starter::STARTER_TEMPLATE};
use crate::entry::KnownFolderKind;
use crate::settings::{AppSettings, SidebarSection};
use toml_edit::{Array, DocumentMut, Item, Table, Value as TomlValue};

/// Generates a clean, commented starter `config.toml` tailored for dotfiles.
pub fn render_starter_config_toml(settings: &AppSettings) -> String {
    render_settings_preserving_comments(None, settings)
}

/// Updates an existing `config.toml` document in-place (preserving user comments and layout)
/// or renders the starter template when `existing_raw` is `None` or unparseable.
pub fn render_settings_preserving_comments(
    existing_raw: Option<&str>,
    settings: &AppSettings,
) -> String {
    let mut doc = existing_raw
        .and_then(|raw| raw.parse::<DocumentMut>().ok())
        .unwrap_or_else(|| {
            STARTER_TEMPLATE
                .parse::<DocumentMut>()
                .expect("built-in starter config.toml must be valid TOML")
        });
    apply_settings_to_toml_doc(&mut doc, settings);
    doc.to_string()
}

fn ensure_table<'a>(doc: &'a mut DocumentMut, name: &str) -> &'a mut Table {
    if !doc.contains_key(name) || !doc[name].is_table() {
        let mut t = Table::new();
        t.set_implicit(false);
        doc[name] = Item::Table(t);
    }
    doc[name].as_table_mut().expect("table ensured above")
}

fn toml_str_array(items: impl IntoIterator<Item = String>) -> TomlValue {
    TomlValue::Array(items.into_iter().collect::<Array>())
}

/// Sets `key` in `table` to `value`, keeping what the user wrote around it: a value equal to
/// the one there is left as written (an array's own comments too), and a changed one keeps
/// the old value's spacing and trailing comment.
fn set_value(table: &mut Table, key: &str, value: impl Into<TomlValue>) {
    let mut value = value.into();
    if let Some(old) = table.get(key).and_then(Item::as_value) {
        if same_value(old, &value) {
            return;
        }
        *value.decor_mut() = old.decor().clone();
    }
    table[key] = Item::Value(value);
}

/// Whether `a` and `b` hold the same value, whatever their comments and spacing.
fn same_value(a: &TomlValue, b: &TomlValue) -> bool {
    match (a, b) {
        (TomlValue::Array(a), TomlValue::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same_value(a, b))
        }
        _ => {
            let (mut a, mut b) = (a.clone(), b.clone());
            a.decor_mut().clear();
            b.decor_mut().clear();
            a.to_string() == b.to_string()
        }
    }
}

fn set_opt_str(table: &mut Table, key: &str, value: &Option<String>) {
    match value {
        Some(v) if !v.trim().is_empty() => {
            set_value(table, key, v.as_str());
        }
        _ => {
            table.remove(key);
        }
    }
}

fn set_opt_hex(table: &mut Table, key: &str, value: Option<u32>) {
    match value {
        Some(c) => {
            set_value(table, key, format_hex_color(c));
        }
        None => {
            table.remove(key);
        }
    }
}

/// Older names `parse` still accepts for a key, by table. A save writes the current name, so it
/// removes these: with both present the next load fails on a duplicate key.
const KEY_ALIASES: &[(&str, &[&str])] = &[
    ("appearance", &["font_size", "mono_font_size"]),
    ("layout", &["view_mode", "group_by"]),
    ("tools", &["terminal", "editor"]),
    (
        "colors",
        &[
            "accent_primary",
            "success",
            "warning",
            "error",
            "info",
            "violet",
        ],
    ),
];

fn remove_key_aliases(doc: &mut DocumentMut) {
    for (table, aliases) in KEY_ALIASES {
        if let Some(table) = doc.get_mut(table).and_then(Item::as_table_mut) {
            for alias in *aliases {
                table.remove(alias);
            }
        }
    }
}

fn apply_settings_to_toml_doc(doc: &mut DocumentMut, settings: &AppSettings) {
    remove_key_aliases(doc);
    update_appearance(doc, settings);
    update_colors(doc, settings);
    update_layout(doc, settings);
    update_behavior(doc, settings);
    update_tools(doc, settings);
    update_favorite_keys(doc, settings);
    update_keybindings(doc, settings);
}

fn update_appearance(doc: &mut DocumentMut, settings: &AppSettings) {
    let table = ensure_table(doc, "appearance");
    set_value(table, "theme", settings.theme.as_toml_str());
    set_value(table, "accent", settings.accent.as_toml_str());
    set_opt_str(table, "theme_file", &settings.theme_file);
    set_value(table, "icon_style", settings.icon_style.as_toml_str());
    set_value(table, "icon_theme", settings.icon_theme.as_str());
    set_opt_str(table, "font_family", &settings.font_family);
    set_opt_str(table, "mono_font_family", &settings.mono_font_family);
    set_value(table, "reduce_motion", settings.reduce_motion);
    set_value(table, "font_size_px", i64::from(settings.font_size_px));
    set_value(
        table,
        "mono_font_size_px",
        i64::from(settings.mono_font_size_px),
    );
    set_value(
        table,
        "interface_size",
        settings.interface_size.as_toml_str(),
    );
    set_value(table, "grid_item_size", i64::from(settings.grid_item_size));
    set_value(table, "radius", i64::from(settings.radius));
    set_value(table, "row_radius", i64::from(settings.row_radius));
}

fn update_colors(doc: &mut DocumentMut, settings: &AppSettings) {
    // Only write keys that are actually overridden (preserve commented examples).
    if !settings.colors.is_empty() || doc.contains_key("colors") {
        let table = ensure_table(doc, "colors");
        for (key, value) in settings.colors.named() {
            set_opt_hex(table, key, value);
        }
    }
}

fn update_layout(doc: &mut DocumentMut, settings: &AppSettings) {
    let table = ensure_table(doc, "layout");
    let names = [
        ("size_unit", settings.size_unit.as_toml_str()),
        (
            "default_view_mode",
            settings.default_view_mode.as_toml_str(),
        ),
        ("default_group_by", settings.default_group_by.as_toml_str()),
    ];
    let flags = [
        ("show_hidden_files", settings.show_hidden_files),
        ("show_file_extensions", settings.show_file_extensions),
        ("show_sidebar", settings.show_sidebar),
    ];
    names
        .into_iter()
        .for_each(|(key, v)| set_value(table, key, v));
    flags
        .into_iter()
        .for_each(|(key, v)| set_value(table, key, v));
    update_details_columns(table, settings);
    update_sidebar_layout(table, settings);
}

fn update_details_columns(table: &mut Table, settings: &AppSettings) {
    let widths = [
        ("details_col_name", settings.details_col_name),
        ("details_col_modified", settings.details_col_modified),
        ("details_col_type", settings.details_col_type),
        ("details_col_size", settings.details_col_size),
    ];
    widths
        .into_iter()
        .for_each(|(key, v)| set_value(table, key, i64::from(v)));
}

fn update_sidebar_layout(table: &mut Table, settings: &AppSettings) {
    let pinned = settings
        .pinned_folders
        .iter()
        .map(|p| p.to_string_lossy().into_owned());
    let lists = [
        (
            "sidebar_section_order",
            section_names(&settings.sidebar_section_order),
        ),
        (
            "hidden_sidebar_sections",
            section_names(&settings.hidden_sidebar_sections),
        ),
        (
            "collapsed_sidebar_sections",
            section_names(&settings.collapsed_sidebar_sections),
        ),
        (
            "quick_access_order",
            folder_kind_names(&settings.quick_access_order),
        ),
        (
            "hidden_quick_access",
            folder_kind_names(&settings.hidden_quick_access),
        ),
        ("pinned_folders", toml_str_array(pinned)),
    ];
    lists
        .into_iter()
        .for_each(|(key, v)| set_value(table, key, v));
}

fn section_names(sections: &[SidebarSection]) -> TomlValue {
    toml_str_array(sections.iter().map(|sec| sec.as_toml_str().to_string()))
}

fn folder_kind_names(kinds: &[KnownFolderKind]) -> TomlValue {
    toml_str_array(
        kinds
            .iter()
            .filter_map(|k| serde_json::to_value(k).ok())
            .filter_map(|v| v.as_str().map(ToOwned::to_owned)),
    )
}

fn update_behavior(doc: &mut DocumentMut, settings: &AppSettings) {
    let table = ensure_table(doc, "behavior");
    set_value(
        table,
        "calculate_folder_sizes",
        settings.calculate_folder_sizes,
    );
    set_value(
        table,
        "restore_tabs_on_startup",
        settings.restore_tabs_on_startup,
    );
    set_value(table, "sync_gtk_bookmarks", settings.sync_gtk_bookmarks);
}

fn update_tools(doc: &mut DocumentMut, settings: &AppSettings) {
    let table = ensure_table(doc, "tools");
    set_value(
        table,
        "terminal_command",
        settings.terminal_command.as_str(),
    );
    set_value(table, "editor_command", settings.editor_command.as_str());
    set_value(
        table,
        "quicklook_video_muted",
        settings.quicklook_video_muted,
    );
    set_value(
        table,
        "quicklook_video_volume",
        i64::from(settings.quicklook_video_volume),
    );
}

/// Patches `[keybindings]` in place, so comments on the actions that stay are kept.
fn update_keybindings(doc: &mut DocumentMut, settings: &AppSettings) {
    if settings.keybindings.is_empty() && !doc.contains_key("keybindings") {
        return;
    }
    let table = ensure_table(doc, "keybindings");
    table.retain(|id, _| settings.keybindings.contains_key(id));
    for (id, keys) in &settings.keybindings {
        set_value(table, id, toml_str_array(keys.iter().cloned()));
    }
}

/// Patches `[favorite_keys]` in place, so comments on the keys that stay are kept.
fn update_favorite_keys(doc: &mut DocumentMut, settings: &AppSettings) {
    if settings.favorite_keys.is_empty() && !doc.contains_key("favorite_keys") {
        return;
    }
    let table = ensure_table(doc, "favorite_keys");
    table.retain(|key, _| {
        let mut chars = key.chars();
        matches!((chars.next(), chars.next()), (Some(c), None) if settings.favorite_keys.contains_key(&c))
    });
    for (key, path) in &settings.favorite_keys {
        set_value(
            table,
            key.to_string().as_str(),
            path.to_string_lossy().into_owned(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_toml::parse_config_toml;
    use crate::{AccentPreset, InterfaceSize, ViewMode};

    /// A save keeps the comments on the keys it writes: an unchanged value as written
    /// (an array's comments inside too), a changed one with its trailing comment.
    #[test]
    fn a_save_keeps_comments_on_the_keys_it_writes() {
        let raw = "[appearance]\n\
                   theme = \"files_dark\" # I like dark\n\
                   font_size_px = 16 # bigger\n\
                   [layout]\n\
                   show_hidden_files = true # keep\n\
                   pinned_folders = [\n    \"/srv/a\", # work\n    \"/srv/b\",\n]\n\
                   [favorite_keys]\n\
                   a = \"/srv/a\" # work\n\
                   b = \"/srv/b\"\n";
        let mut settings = parse_config_toml(raw).unwrap().settings;
        settings.font_size_px = 18;
        let saved = render_settings_preserving_comments(Some(raw), &settings);

        for kept in [
            "theme = \"files_dark\" # I like dark",
            "font_size_px = 18 # bigger",
            "show_hidden_files = true # keep",
            "\"/srv/a\", # work",
            "a = \"/srv/a\" # work",
        ] {
            assert!(saved.contains(kept), "{kept:?} missing in:\n{saved}");
        }
        assert_eq!(parse_config_toml(&saved).unwrap().settings.font_size_px, 18);
    }

    #[test]
    fn columns_config_round_trip() {
        let defaults = AppSettings::default();
        assert_eq!(defaults.default_view_mode, ViewMode::Columns);
        assert_eq!(ViewMode::default(), ViewMode::Columns);
        let config = render_starter_config_toml(&defaults);
        assert_eq!(
            parse_config_toml(&config)
                .unwrap()
                .settings
                .default_view_mode,
            ViewMode::Columns
        );
        assert_eq!(
            ViewMode::Columns.for_location(&crate::Location::Trash),
            ViewMode::Details
        );
    }

    /// Quick Access folders are written lowercase, like every other list in the file.
    #[test]
    fn quick_access_folders_are_saved_lowercase() {
        use crate::entry::KnownFolderKind::{Downloads, Music};
        let settings = AppSettings {
            quick_access_order: vec![Music, Downloads],
            hidden_quick_access: vec![Music],
            ..AppSettings::default()
        };
        let config = render_starter_config_toml(&settings);
        assert!(
            config.contains("quick_access_order = [\"music\", \"downloads\"]")
                && config.contains("hidden_quick_access = [\"music\"]"),
            "{config}"
        );
        assert_eq!(parse_config_toml(&config).unwrap().settings, settings);
    }

    #[test]
    fn a_save_replaces_older_key_names_so_the_config_still_loads() {
        let initial = r##"
[appearance]
font_size = 18
mono_font_size = 15

[layout]
view_mode = "grid"
group_by = "type"

[tools]
terminal = "foot"
editor = "nvim"

[colors]
accent_primary = "#112233"
success = "#00ff00"
"##;
        let settings = parse_config_toml(initial).unwrap().settings;
        let updated = render_settings_preserving_comments(Some(initial), &settings);
        let reloaded = parse_config_toml(&updated)
            .unwrap_or_else(|err| panic!("{err}\n{updated}"))
            .settings;
        assert_eq!(reloaded, settings);
        assert_eq!(reloaded.font_size_px, 18);
        assert_eq!(reloaded.default_view_mode, ViewMode::Grid);
        assert_eq!(reloaded.terminal_command, "foot");
        assert_eq!(reloaded.colors.accent, Some(0x112233));
    }

    #[test]
    fn a_save_keeps_comments_in_favorite_keys() {
        let initial = r##"
[layout]
pinned_folders = ["/srv/media", "/srv/work"]

[favorite_keys]
# Media library
m = "/srv/media"
# Work tree
w = "/srv/work"
"##;
        let mut settings = parse_config_toml(initial).unwrap().settings;
        assert!(settings.unpin_folder(std::path::Path::new("/srv/work")));
        let updated = render_settings_preserving_comments(Some(initial), &settings);
        assert!(
            updated.contains("# Media library\nm = \"/srv/media\""),
            "{updated}"
        );
        assert!(!updated.contains("/srv/work"), "{updated}");
        assert_eq!(parse_config_toml(&updated).unwrap().settings, settings);
    }

    #[test]
    fn preserves_user_comments_when_saving_from_gui() {
        let initial = r##"
# My custom Hyprland dotfile comment
[appearance]
theme = "files_dark"
# Keep this comment right above accent!
accent = "files_blue"

[colors]
# Catppuccin base
bg_base = "#1e1e2e"
"##;
        let mut settings = parse_config_toml(initial).unwrap().settings;
        settings.accent = AccentPreset::Emerald;
        settings.interface_size = InterfaceSize::Biggest;

        let updated = render_settings_preserving_comments(Some(initial), &settings);
        assert!(updated.contains("# My custom Hyprland dotfile comment"));
        assert!(updated.contains("# Keep this comment right above accent!"));
        assert!(updated.contains("# Catppuccin base"));
        let reparsed = parse_config_toml(&updated).unwrap().settings;
        assert_eq!(reparsed.accent, AccentPreset::Emerald);
        assert_eq!(reparsed.interface_size, InterfaceSize::Biggest);
        assert_eq!(reparsed.colors.bg_base, Some(0x1e1e2e));
    }

    #[test]
    fn keybindings_survive_a_save_and_a_reset_removes_them() {
        let raw = "[keybindings]\nrename = [\"f6\"] # like mc\nfavorites = []\n";
        let mut settings = parse_config_toml(raw).unwrap().settings;
        assert_eq!(settings.keybindings["rename"], ["f6"]);
        assert!(settings.keybindings["favorites"].is_empty());

        settings.keybindings.remove("favorites");
        let saved = render_settings_preserving_comments(Some(raw), &settings);
        assert!(saved.contains("rename = [\"f6\"] # like mc"), "{saved}");
        let reparsed = parse_config_toml(&saved).unwrap().settings;
        assert_eq!(reparsed.keybindings, settings.keybindings);
    }

    #[test]
    fn favorite_keys_survive_gui_save_and_follow_unpin() {
        let initial = r#"
[layout]
pinned_folders = ["/syncthing/Sync", "/syncthing/Shared", "/mnt"]

[favorite_keys]
s = "/syncthing/Sync"
S = "/syncthing/Shared"
"#;
        let mut settings = parse_config_toml(initial).unwrap().settings;
        assert_eq!(
            settings.favorite_for_key('S'),
            Some(std::path::Path::new("/syncthing/Shared"))
        );
        assert_eq!(
            settings.favorite_key(std::path::Path::new("/mnt")),
            Some('m')
        );

        settings.unpin_folder(std::path::Path::new("/syncthing/Sync"));
        let saved = render_settings_preserving_comments(Some(initial), &settings);
        let reparsed = parse_config_toml(&saved).unwrap().settings;

        assert_eq!(reparsed.favorite_keys, settings.favorite_keys);
        assert_eq!(reparsed.favorite_for_key('s'), None);
        assert_eq!(
            reparsed.favorite_for_key('m'),
            Some(std::path::Path::new("/mnt"))
        );
    }

    #[test]
    fn rejects_favorite_key_longer_than_one_character() {
        let error = parse_config_toml("[favorite_keys]\nsy = \"/syncthing/Sync\"\n").unwrap_err();
        assert_eq!(
            error,
            "favorite_keys: key \"sy\" must be a single character"
        );
    }

    #[test]
    fn starter_template_round_trips_cleanly() {
        let defaults = AppSettings::default();
        let toml_text = render_starter_config_toml(&defaults);
        let parsed = parse_config_toml(&toml_text).unwrap().settings;
        assert_eq!(parsed, defaults);
    }

    #[test]
    fn starter_template_defaults_to_system_accent() {
        let defaults = AppSettings::default();
        assert_eq!(defaults.accent, AccentPreset::System);
        assert!(super::STARTER_TEMPLATE.contains("accent = \"system\""));
        let parsed = parse_config_toml(super::STARTER_TEMPLATE).unwrap().settings;
        assert_eq!(parsed, defaults);
    }

    #[test]
    fn saved_accent_values_and_colors_survive_a_save() {
        for accent in AccentPreset::ALL {
            let initial = format!(
                "[appearance]\naccent = \"{}\"\n[colors]\naccent = \"#112233\"\nbg_base = \"#1e1e2e\"\nsyntax_keyword = \"#f38ba8\"\n",
                accent.as_toml_str()
            );
            let settings = parse_config_toml(&initial).unwrap().settings;
            assert_eq!(settings.accent, accent);
            assert_eq!(settings.colors.accent, Some(0x112233));
            assert_eq!(settings.colors.bg_base, Some(0x1e1e2e));
            assert_eq!(settings.colors.syntax_keyword, Some(0xf38ba8));
            let updated = render_settings_preserving_comments(Some(&initial), &settings);
            assert_eq!(parse_config_toml(&updated).unwrap().settings, settings);
        }
    }
}
