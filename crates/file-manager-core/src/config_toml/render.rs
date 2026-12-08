//! Render TOML settings while preserving document comments and layout.

use super::{format_hex_color, starter::STARTER_TEMPLATE};
use crate::settings::AppSettings;
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, Value as TomlValue};

/// Generates a clean, commented starter `config.toml` tailored for dotfiles & Linux/Windows ricing.
pub fn render_starter_config_toml(settings: &AppSettings) -> String {
    let mut doc = STARTER_TEMPLATE
        .parse::<DocumentMut>()
        .expect("built-in starter config.toml must be valid TOML");
    apply_settings_to_toml_doc(&mut doc, settings);
    doc.to_string()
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

fn apply_settings_to_toml_doc(doc: &mut DocumentMut, s: &AppSettings) {
    // [appearance]
    {
        let t = ensure_table(doc, "appearance");
        t["theme"] = toml_edit::value(s.theme.as_toml_str());
        t["accent"] = toml_edit::value(s.accent.as_toml_str());
        set_opt_str(t, "theme_file", &s.theme_file);
        t["window_backdrop"] = toml_edit::value(s.window_backdrop.as_toml_str());
        t["backdrop_opacity"] = toml_edit::value(i64::from(s.backdrop_opacity));
        t["icon_style"] = toml_edit::value(s.icon_style.as_toml_str());
        t["icon_theme"] = toml_edit::value(s.icon_theme.as_str());
        set_opt_str(t, "font_family", &s.font_family);
        set_opt_str(t, "mono_font_family", &s.mono_font_family);
        t["font_size_px"] = toml_edit::value(i64::from(s.font_size_px));
        t["mono_font_size_px"] = toml_edit::value(i64::from(s.mono_font_size_px));
        t["ui_scale_pct"] = toml_edit::value(i64::from(s.ui_scale_pct));
        t["grid_item_size"] = toml_edit::value(i64::from(s.grid_item_size));
        t["radius"] = toml_edit::value(i64::from(s.radius));
        t["row_radius"] = toml_edit::value(i64::from(s.row_radius));
    }

    // [colors] — only write keys that are actually overridden (preserve commented examples)
    if !s.colors.is_empty() || doc.contains_key("colors") {
        let t = ensure_table(doc, "colors");
        set_opt_hex(t, "bg_base", s.colors.bg_base);
        set_opt_hex(t, "bg_surface", s.colors.bg_surface);
        set_opt_hex(t, "bg_elevated", s.colors.bg_elevated);
        set_opt_hex(t, "bg_hover", s.colors.bg_hover);
        set_opt_hex(t, "border_subtle", s.colors.border_subtle);
        set_opt_hex(t, "border", s.colors.border);
        set_opt_hex(t, "resize_hover", s.colors.resize_hover);
        set_opt_hex(t, "text_primary", s.colors.text_primary);
        set_opt_hex(t, "text_secondary", s.colors.text_secondary);
        set_opt_hex(t, "text_muted", s.colors.text_muted);
        set_opt_hex(t, "accent", s.colors.accent);
        set_opt_hex(t, "accent_hover", s.colors.accent_hover);
        set_opt_hex(t, "accent_active", s.colors.accent_active);
        set_opt_hex(t, "accent_fg", s.colors.accent_fg);
        set_opt_hex(t, "status_success", s.colors.status_success);
        set_opt_hex(t, "status_warning", s.colors.status_warning);
        set_opt_hex(t, "status_error", s.colors.status_error);
        set_opt_hex(t, "status_info", s.colors.status_info);
        set_opt_hex(t, "status_violet", s.colors.status_violet);
        set_opt_hex(t, "media_video", s.colors.media_video);
        set_opt_hex(t, "media_audio", s.colors.media_audio);
        set_opt_hex(t, "syntax_keyword", s.colors.syntax_keyword);
        set_opt_hex(t, "syntax_string", s.colors.syntax_string);
        set_opt_hex(t, "syntax_comment", s.colors.syntax_comment);
        set_opt_hex(t, "syntax_type", s.colors.syntax_type);
        set_opt_hex(t, "syntax_number", s.colors.syntax_number);
        set_opt_hex(t, "danger_hover", s.colors.danger_hover);
        set_opt_hex(t, "danger_active", s.colors.danger_active);
        set_opt_hex(t, "danger_fg", s.colors.danger_fg);
    }

    // [layout]
    {
        let t = ensure_table(doc, "layout");
        t["size_unit"] = toml_edit::value(s.size_unit.as_toml_str());
        t["default_view_mode"] = toml_edit::value(s.default_view_mode.as_toml_str());
        t["default_group_by"] = toml_edit::value(s.default_group_by.as_toml_str());
        t["show_tabs"] = toml_edit::value(s.show_tabs);
        t["show_brand_title"] = toml_edit::value(s.show_brand_title);
        t["show_hidden_files"] = toml_edit::value(s.show_hidden_files);
        t["show_file_extensions"] = toml_edit::value(s.show_file_extensions);
        t["show_sidebar"] = toml_edit::value(s.show_sidebar);
        t["show_inspector"] = toml_edit::value(s.show_inspector);
        t["details_col_name"] = toml_edit::value(i64::from(s.details_col_name));
        t["details_col_modified"] = toml_edit::value(i64::from(s.details_col_modified));
        t["details_col_type"] = toml_edit::value(i64::from(s.details_col_type));
        t["details_col_size"] = toml_edit::value(i64::from(s.details_col_size));
        t["sidebar_section_order"] = toml_str_array(
            s.sidebar_section_order
                .iter()
                .map(|sec| sec.as_toml_str().to_string()),
        );
        t["hidden_sidebar_sections"] = toml_str_array(
            s.hidden_sidebar_sections
                .iter()
                .map(|sec| sec.as_toml_str().to_string()),
        );
        t["collapsed_sidebar_sections"] = toml_str_array(
            s.collapsed_sidebar_sections
                .iter()
                .map(|sec| sec.as_toml_str().to_string()),
        );
        t["quick_access_order"] = toml_str_array(
            s.quick_access_order
                .iter()
                .filter_map(|k| serde_json::to_value(k).ok())
                .filter_map(|v| v.as_str().map(ToOwned::to_owned)),
        );
        t["hidden_quick_access"] = toml_str_array(
            s.hidden_quick_access
                .iter()
                .filter_map(|k| serde_json::to_value(k).ok())
                .filter_map(|v| v.as_str().map(ToOwned::to_owned)),
        );
        t["pinned_folders"] = toml_str_array(
            s.pinned_folders
                .iter()
                .map(|p| p.to_string_lossy().into_owned()),
        );
    }

    // [behavior]
    {
        let t = ensure_table(doc, "behavior");
        t["calculate_folder_sizes"] = toml_edit::value(s.calculate_folder_sizes);
        t["use_mft_service"] = toml_edit::value(s.use_mft_service);
        t["replace_default_explorer"] = toml_edit::value(s.replace_default_explorer);
        t["intercept_win_e"] = toml_edit::value(s.intercept_win_e);
        t["win_e_new_window"] = toml_edit::value(s.win_e_new_window);
        t["keep_running_in_background"] = toml_edit::value(s.keep_running_in_background);
        t["start_minimized_with_windows"] = toml_edit::value(s.start_minimized_with_windows);
        t["native_context_menu_default"] = toml_edit::value(s.native_context_menu_default);
        t["restore_tabs_on_startup"] = toml_edit::value(s.restore_tabs_on_startup);
        t["sync_gtk_bookmarks"] = toml_edit::value(s.sync_gtk_bookmarks);
    }

    // [tools]
    {
        let t = ensure_table(doc, "tools");
        t["terminal_command"] = toml_edit::value(s.terminal_command.as_str());
        t["editor_command"] = toml_edit::value(s.editor_command.as_str());
        t["quicklook_video_muted"] = toml_edit::value(s.quicklook_video_muted);
        t["quicklook_video_volume"] = toml_edit::value(i64::from(s.quicklook_video_volume));
    }

    // [[scripts]]
    if s.scripts.is_empty() {
        doc.remove("scripts");
    } else {
        let mut arr = ArrayOfTables::new();
        for sc in &s.scripts {
            let mut tbl = Table::new();
            tbl["name"] = toml_edit::value(sc.name.as_str());
            tbl["command"] = toml_edit::value(sc.command.as_str());
            if !sc.args.is_empty() {
                tbl["args"] = toml_str_array(sc.args.iter().cloned());
            }
            if !sc.extensions.is_empty() {
                tbl["extensions"] = toml_str_array(sc.extensions.iter().cloned());
            }
            tbl["target"] = toml_edit::value(sc.target.as_toml_str());
            if sc.terminal {
                tbl["terminal"] = toml_edit::value(true);
            }
            if sc.confirm {
                tbl["confirm"] = toml_edit::value(true);
            }
            arr.push(tbl);
        }
        doc["scripts"] = Item::ArrayOfTables(arr);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AccentPreset, ViewMode, parse_config_toml};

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
        settings.ui_scale_pct = 115;

        let updated = render_settings_preserving_comments(Some(initial), &settings);
        assert!(updated.contains("# My custom Hyprland dotfile comment"));
        assert!(updated.contains("# Keep this comment right above accent!"));
        assert!(updated.contains("# Catppuccin base"));
        let reparsed = parse_config_toml(&updated).unwrap();
        assert_eq!(reparsed.accent, AccentPreset::Emerald);
        assert_eq!(reparsed.ui_scale_pct, 115);
        assert_eq!(reparsed.colors.bg_base, Some(0x1e1e2e));
    }

    #[test]
    fn starter_template_round_trips_cleanly() {
        let defaults = AppSettings::default();
        let toml_text = render_starter_config_toml(&defaults);
        let parsed = parse_config_toml(&toml_text).unwrap();
        assert_eq!(parsed, defaults);
    }
}
