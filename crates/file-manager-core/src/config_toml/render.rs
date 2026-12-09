//! Render TOML settings while preserving document comments and layout.

use super::{format_hex_color, starter::STARTER_TEMPLATE};
use crate::settings::AppSettings;
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, Value as TomlValue};

/// Generates a clean, commented starter `config.toml` tailored for dotfiles & Linux/Windows ricing.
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

fn toml_str_array(items: impl IntoIterator<Item = String>) -> Item {
    let mut arr = Array::new();
    for s in items {
        arr.push(s);
    }
    Item::Value(TomlValue::Array(arr))
}

fn set_opt_str(table: &mut Table, key: &str, value: &Option<String>) {
    match value {
        Some(v) if !v.trim().is_empty() => {
            table[key] = toml_edit::value(v.as_str());
        }
        _ => {
            table.remove(key);
        }
    }
}

fn set_opt_hex(table: &mut Table, key: &str, value: Option<u32>) {
    match value {
        Some(c) => {
            table[key] = toml_edit::value(format_hex_color(c));
        }
        None => {
            table.remove(key);
        }
    }
}

fn apply_settings_to_toml_doc(doc: &mut DocumentMut, settings: &AppSettings) {
    update_appearance(doc, settings);
    update_colors(doc, settings);
    update_layout(doc, settings);
    update_behavior(doc, settings);
    update_tools(doc, settings);
    update_scripts(doc, settings);
    update_favorite_keys(doc, settings);
}

fn update_appearance(doc: &mut DocumentMut, settings: &AppSettings) {
    let table = ensure_table(doc, "appearance");
    table["theme"] = toml_edit::value(settings.theme.as_toml_str());
    table["accent"] = toml_edit::value(settings.accent.as_toml_str());
    set_opt_str(table, "theme_file", &settings.theme_file);
    table["window_backdrop"] = toml_edit::value(settings.window_backdrop.as_toml_str());
    table["backdrop_opacity"] = toml_edit::value(i64::from(settings.backdrop_opacity));
    table["icon_style"] = toml_edit::value(settings.icon_style.as_toml_str());
    table["icon_theme"] = toml_edit::value(settings.icon_theme.as_str());
    set_opt_str(table, "font_family", &settings.font_family);
    set_opt_str(table, "mono_font_family", &settings.mono_font_family);
    table["font_size_px"] = toml_edit::value(i64::from(settings.font_size_px));
    table["mono_font_size_px"] = toml_edit::value(i64::from(settings.mono_font_size_px));
    table["interface_size"] = toml_edit::value(settings.interface_size.as_toml_str());
    table["grid_item_size"] = toml_edit::value(i64::from(settings.grid_item_size));
    table["radius"] = toml_edit::value(i64::from(settings.radius));
    table["row_radius"] = toml_edit::value(i64::from(settings.row_radius));
}

fn update_colors(doc: &mut DocumentMut, settings: &AppSettings) {
    // Only write keys that are actually overridden (preserve commented examples).
    if !settings.colors.is_empty() || doc.contains_key("colors") {
        let table = ensure_table(doc, "colors");
        set_opt_hex(table, "bg_base", settings.colors.bg_base);
        set_opt_hex(table, "bg_surface", settings.colors.bg_surface);
        set_opt_hex(table, "bg_elevated", settings.colors.bg_elevated);
        set_opt_hex(table, "bg_hover", settings.colors.bg_hover);
        set_opt_hex(table, "border_subtle", settings.colors.border_subtle);
        set_opt_hex(table, "border", settings.colors.border);
        set_opt_hex(table, "resize_hover", settings.colors.resize_hover);
        set_opt_hex(table, "text_primary", settings.colors.text_primary);
        set_opt_hex(table, "text_secondary", settings.colors.text_secondary);
        set_opt_hex(table, "text_muted", settings.colors.text_muted);
        set_opt_hex(table, "accent", settings.colors.accent);
        set_opt_hex(table, "accent_hover", settings.colors.accent_hover);
        set_opt_hex(table, "accent_active", settings.colors.accent_active);
        set_opt_hex(table, "accent_fg", settings.colors.accent_fg);
        set_opt_hex(table, "status_success", settings.colors.status_success);
        set_opt_hex(table, "status_warning", settings.colors.status_warning);
        set_opt_hex(table, "status_error", settings.colors.status_error);
        set_opt_hex(table, "status_info", settings.colors.status_info);
        set_opt_hex(table, "status_violet", settings.colors.status_violet);
        set_opt_hex(table, "media_video", settings.colors.media_video);
        set_opt_hex(table, "media_audio", settings.colors.media_audio);
        set_opt_hex(table, "syntax_keyword", settings.colors.syntax_keyword);
        set_opt_hex(table, "syntax_string", settings.colors.syntax_string);
        set_opt_hex(table, "syntax_comment", settings.colors.syntax_comment);
        set_opt_hex(table, "syntax_type", settings.colors.syntax_type);
        set_opt_hex(table, "syntax_number", settings.colors.syntax_number);
        set_opt_hex(table, "danger_hover", settings.colors.danger_hover);
        set_opt_hex(table, "danger_active", settings.colors.danger_active);
        set_opt_hex(table, "danger_fg", settings.colors.danger_fg);
    }
}

fn update_layout(doc: &mut DocumentMut, settings: &AppSettings) {
    let table = ensure_table(doc, "layout");
    table["size_unit"] = toml_edit::value(settings.size_unit.as_toml_str());
    table["default_view_mode"] = toml_edit::value(settings.default_view_mode.as_toml_str());
    table["default_group_by"] = toml_edit::value(settings.default_group_by.as_toml_str());
    table["show_tabs"] = toml_edit::value(settings.show_tabs);
    table["show_brand_title"] = toml_edit::value(settings.show_brand_title);
    table["show_hidden_files"] = toml_edit::value(settings.show_hidden_files);
    table["show_file_extensions"] = toml_edit::value(settings.show_file_extensions);
    table["show_sidebar"] = toml_edit::value(settings.show_sidebar);
    table["show_inspector"] = toml_edit::value(settings.show_inspector);
    table["details_col_name"] = toml_edit::value(i64::from(settings.details_col_name));
    table["details_col_modified"] = toml_edit::value(i64::from(settings.details_col_modified));
    table["details_col_type"] = toml_edit::value(i64::from(settings.details_col_type));
    table["details_col_size"] = toml_edit::value(i64::from(settings.details_col_size));
    update_sidebar_layout(table, settings);
}

fn update_sidebar_layout(table: &mut Table, settings: &AppSettings) {
    table["sidebar_section_order"] = toml_str_array(
        settings
            .sidebar_section_order
            .iter()
            .map(|sec| sec.as_toml_str().to_string()),
    );
    table["hidden_sidebar_sections"] = toml_str_array(
        settings
            .hidden_sidebar_sections
            .iter()
            .map(|sec| sec.as_toml_str().to_string()),
    );
    table["collapsed_sidebar_sections"] = toml_str_array(
        settings
            .collapsed_sidebar_sections
            .iter()
            .map(|sec| sec.as_toml_str().to_string()),
    );
    table["quick_access_order"] = toml_str_array(
        settings
            .quick_access_order
            .iter()
            .filter_map(|k| serde_json::to_value(k).ok())
            .filter_map(|v| v.as_str().map(ToOwned::to_owned)),
    );
    table["hidden_quick_access"] = toml_str_array(
        settings
            .hidden_quick_access
            .iter()
            .filter_map(|k| serde_json::to_value(k).ok())
            .filter_map(|v| v.as_str().map(ToOwned::to_owned)),
    );
    table["pinned_folders"] = toml_str_array(
        settings
            .pinned_folders
            .iter()
            .map(|p| p.to_string_lossy().into_owned()),
    );
}

fn update_behavior(doc: &mut DocumentMut, settings: &AppSettings) {
    let table = ensure_table(doc, "behavior");
    table["calculate_folder_sizes"] = toml_edit::value(settings.calculate_folder_sizes);
    table["use_mft_service"] = toml_edit::value(settings.use_mft_service);
    table["replace_default_explorer"] = toml_edit::value(settings.replace_default_explorer);
    table["intercept_win_e"] = toml_edit::value(settings.intercept_win_e);
    table["win_e_new_window"] = toml_edit::value(settings.win_e_new_window);
    table["keep_running_in_background"] = toml_edit::value(settings.keep_running_in_background);
    table["start_minimized_with_windows"] = toml_edit::value(settings.start_minimized_with_windows);
    table["native_context_menu_default"] = toml_edit::value(settings.native_context_menu_default);
    table["restore_tabs_on_startup"] = toml_edit::value(settings.restore_tabs_on_startup);
    table["sync_gtk_bookmarks"] = toml_edit::value(settings.sync_gtk_bookmarks);
}

fn update_tools(doc: &mut DocumentMut, settings: &AppSettings) {
    let table = ensure_table(doc, "tools");
    table["terminal_command"] = toml_edit::value(settings.terminal_command.as_str());
    table["editor_command"] = toml_edit::value(settings.editor_command.as_str());
    table["quicklook_video_muted"] = toml_edit::value(settings.quicklook_video_muted);
    table["quicklook_video_volume"] = toml_edit::value(i64::from(settings.quicklook_video_volume));
}

fn update_favorite_keys(doc: &mut DocumentMut, settings: &AppSettings) {
    if settings.favorite_keys.is_empty() {
        doc.remove("favorite_keys");
        return;
    }
    let mut table = Table::new();
    for (key, path) in &settings.favorite_keys {
        table[key.to_string().as_str()] = toml_edit::value(path.to_string_lossy().into_owned());
    }
    doc["favorite_keys"] = Item::Table(table);
}

fn update_scripts(doc: &mut DocumentMut, settings: &AppSettings) {
    if settings.scripts.is_empty() {
        doc.remove("scripts");
        return;
    }
    let mut scripts = ArrayOfTables::new();
    for script in &settings.scripts {
        scripts.push(render_script_table(script));
    }
    doc["scripts"] = Item::ArrayOfTables(scripts);
}

fn render_script_table(script: &super::CustomScript) -> Table {
    let mut table = Table::new();
    table["name"] = toml_edit::value(script.name.as_str());
    table["command"] = toml_edit::value(script.command.as_str());
    if !script.args.is_empty() {
        table["args"] = toml_str_array(script.args.iter().cloned());
    }
    if !script.extensions.is_empty() {
        table["extensions"] = toml_str_array(script.extensions.iter().cloned());
    }
    table["target"] = toml_edit::value(script.target.as_toml_str());
    if script.terminal {
        table["terminal"] = toml_edit::value(true);
    }
    if script.confirm {
        table["confirm"] = toml_edit::value(true);
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AccentPreset, InterfaceSize, ViewMode, parse_config_toml};

    #[test]
    fn columns_config_round_trip() {
        let defaults = AppSettings::default();
        assert_eq!(defaults.default_view_mode, ViewMode::Columns);
        assert_eq!(ViewMode::default(), ViewMode::Columns);
        let config = render_starter_config_toml(&defaults);
        assert_eq!(
            parse_config_toml(&config).unwrap().default_view_mode,
            ViewMode::Columns
        );
        assert_eq!(
            ViewMode::Columns.for_location(&crate::Location::Home),
            ViewMode::Details
        );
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
        let mut settings = parse_config_toml(initial).unwrap();
        settings.accent = AccentPreset::Emerald;
        settings.interface_size = InterfaceSize::Biggest;

        let updated = render_settings_preserving_comments(Some(initial), &settings);
        assert!(updated.contains("# My custom Hyprland dotfile comment"));
        assert!(updated.contains("# Keep this comment right above accent!"));
        assert!(updated.contains("# Catppuccin base"));
        let reparsed = parse_config_toml(&updated).unwrap();
        assert_eq!(reparsed.accent, AccentPreset::Emerald);
        assert_eq!(reparsed.interface_size, InterfaceSize::Biggest);
        assert_eq!(reparsed.colors.bg_base, Some(0x1e1e2e));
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
        let mut settings = parse_config_toml(initial).unwrap();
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
        let reparsed = parse_config_toml(&saved).unwrap();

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
        let parsed = parse_config_toml(&toml_text).unwrap();
        assert_eq!(parsed, defaults);
    }
}
