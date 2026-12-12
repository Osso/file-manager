//! Appearance, sidebar, and application settings.

use super::*;

impl Workspace {
    pub fn pin_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        // config.toml is UTF-8 text: such a path would be saved with its bad bytes replaced.
        if path.to_str().is_none() {
            self.show_toast(
                format!(
                    "Cannot pin {}: its name is not valid UTF-8, which config.toml cannot store",
                    path.display()
                ),
                ToastKind::Error,
                cx,
            );
            return;
        }
        if !self.settings.pin_folder(path.clone()) {
            let message = format!("{} is already pinned", path.display());
            self.show_toast(message, ToastKind::Info, cx);
            return;
        }
        if !self.save_settings(cx) {
            return;
        }
        if self.settings.favorite_key(&path).is_some() {
            self.show_toast("Pinned folder to sidebar", ToastKind::Success, cx);
        } else {
            self.show_toast(
                "Pinned folder to sidebar. Every Favorites key is taken, so it has none",
                ToastKind::Info,
                cx,
            );
        }
    }

    pub fn unpin_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.settings.unpin_folder(path) {
            self.save_settings(cx);
            cx.notify();
        }
    }

    /// Follows pins (and their Favorites keys) through every `(old, new)` rename or move the
    /// app itself finished, then saves settings once; a failed save shows its toast. A pin
    /// whose new path is not UTF-8 is unpinned with a toast, as `pin_folder` refuses one.
    pub(super) fn follow_pins_after_moves(
        &mut self,
        pairs: &[(PathBuf, PathBuf)],
        cx: &mut Context<Self>,
    ) {
        if self.settings.rewrite_pinned_after_moves(pairs) {
            let unpinned = self.settings.unpin_non_utf8_folders();
            if !self.save_settings(cx) {
                return;
            }
            for path in unpinned {
                let message = format!(
                    "Unpinned {}: its new name is not valid UTF-8, which config.toml cannot store",
                    path.display()
                );
                self.show_toast(message, ToastKind::Error, cx);
            }
            cx.notify();
        }
    }

    /// Drops pins at or under every finished deletion, then saves settings once. Only
    /// paths that actually went are passed: a failed delete keeps its pin.
    pub(super) fn forget_pins_after_deletes<'a>(
        &mut self,
        gone: impl IntoIterator<Item = &'a PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for path in gone {
            changed |= self.settings.remove_pinned_at_or_under(path);
        }
        if changed {
            self.save_settings(cx);
            cx.notify();
        }
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.settings.show_sidebar = !self.settings.show_sidebar;
        self.save_settings(cx);
        cx.notify();
    }

    pub fn set_settings_category(&mut self, category: SettingsCategory, cx: &mut Context<Self>) {
        if self.settings_category != category {
            self.settings_category = category;
            cx.notify();
        }
    }

    pub fn open_settings_category(&mut self, category: SettingsCategory, cx: &mut Context<Self>) {
        self.settings_category = category;
        self.open_settings_modal(cx);
    }

    pub fn open_settings_modal(&mut self, cx: &mut Context<Self>) {
        self.system_is_dark = system_prefers_dark_mode();
        if self.settings.theme == ThemePreset::FilesSystem {
            apply_theme(self.palette(), &self.settings, cx);
        }
        self.context_menu = None;
        self.quicklook_open = false;
        self.stop_video_playback();
        self.drop_global_search();
        self.bulk_rename = None;
        self.bulk_rename_subs.clear();
        self.command_palette = None;
        self.command_palette_subs.clear();
        self.active_modal = Some(ActiveModal::Settings);
        self.settings_scroll.set_offset(gpui_kit::Point::default());
        cx.notify();
    }

    pub fn set_theme(&mut self, preset: ThemePreset, cx: &mut Context<Self>) {
        self.settings.theme = preset;
        if !self.save_settings(cx) {
            return;
        }
        self.system_is_dark = system_prefers_dark_mode();
        let p = self.palette();
        apply_theme(p, &self.settings, cx);
        if self.quicklook_open {
            self.preview_location = None;
            self.sync_preview_for_selection(cx);
        }
        cx.notify();
    }

    pub fn set_accent(&mut self, preset: AccentPreset, cx: &mut Context<Self>) {
        self.settings.accent = preset;
        if self.save_settings(cx) {
            apply_theme(self.palette(), &self.settings, cx);
            cx.notify();
        }
    }

    pub fn set_interface_size(
        &mut self,
        size: InterfaceSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.interface_size == size {
            return;
        }
        self.settings.interface_size = size;
        if !self.save_settings(cx) {
            return;
        }
        let p = self.palette();
        apply_theme(p, &self.settings, cx);
        window.set_rem_size(px(effective_rem_size(&self.settings)));
        cx.notify();
    }

    pub fn set_grid_item_size(&mut self, tile_px: u16, cx: &mut Context<Self>) {
        let clamped = tile_px.clamp(80, 180);
        if self.settings.grid_item_size == clamped {
            return;
        }
        self.settings.grid_item_size = clamped;
        self.save_settings(cx);
        cx.notify();
    }

    pub fn clear_custom_color_overrides(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.theme_file = None;
        self.settings.colors = ColorOverrides::default();
        if !self.save_settings(cx) {
            return;
        }
        self.effective_colors = ColorOverrides::default();
        self.theme_mode_override = None;
        self.active_theme_name = None;
        self.config_error = None;
        let p = self.palette();
        apply_theme(p, &self.settings, cx);
        self.request_config_reload(window, cx);
        self.show_toast("Cleared custom [colors] / theme_file", ToastKind::Info, cx);
        cx.notify();
    }

    pub fn open_config_file(&mut self, cx: &mut Context<Self>) {
        let path = match self.settings.ensure_config_file_exists() {
            Ok(path) => path,
            Err(err) => return self.show_toast(err, ToastKind::Error, cx),
        };
        // The editor's error is shown either way; the default app is the second try.
        let Err(editor_err) =
            open_in_editor(&path, &self.settings.editor_command, self.error_reporter())
        else {
            return;
        };
        let message = match open_item(&path, self.error_reporter()) {
            Ok(()) => format!("{editor_err}; opened config.toml with the default app"),
            Err(err) => format!("{editor_err}; opening config.toml failed too: {err}"),
        };
        self.show_toast(message, ToastKind::Error, cx);
    }

    pub fn open_config_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = AppSettings::config_dir();
        if let Err(err) = std::fs::create_dir_all(&dir) {
            self.show_toast(
                format!("Failed to create {}: {err}", dir.display()),
                ToastKind::Error,
                cx,
            );
            return;
        }
        self.close_modal(cx);
        self.open_tab_with_selection(Location::local(dir), None, window, cx);
    }

    pub fn request_config_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bus) = cx.try_global::<AppCommandBus>() {
            let _ = bus.tx.unbounded_send(AppCommand::ReloadConfigFromDisk);
        } else {
            let loaded = AppSettings::load_with_diagnostics();
            self.apply_reloaded_config(loaded, window, cx);
        }
    }

    /// A save corrects ignored or clamped values but does not fix a broken theme file.
    pub(crate) fn config_warning(&self) -> Option<String> {
        match (&self.config_notice, &self.config_error) {
            (Some(notice), Some(error)) => Some(format!("{notice}; {error}")),
            (Some(message), None) | (None, Some(message)) => Some(message.clone()),
            (None, None) => None,
        }
    }

    /// Applies a live-reloaded `config.toml` + `theme_file` snapshot without disrupting open tabs.
    /// If the file cannot be loaded, keep the previous settings and report the cause.
    pub fn apply_reloaded_config(
        &mut self,
        loaded: ConfigLoadResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(err) = loaded.config_file_error() {
            self.config_notice = None;
            self.config_error = Some(err.to_owned());
            self.show_toast(
                format!("{err}\nKept the previous settings."),
                ToastKind::Error,
                cx,
            );
            cx.notify();
            return;
        }

        self.effective_colors = loaded.effective_colors;
        self.theme_mode_override = loaded.theme_mode_override;
        self.active_theme_name = loaded.theme_name;
        self.config_notice = loaded.notice;
        self.config_error = loaded.error;
        self.adopt_settings(Arc::new(loaded.settings), window, cx);
        if let Some(err) = self.config_warning() {
            self.show_toast(err, ToastKind::Error, cx);
        } else {
            self.show_toast("Reloaded config.toml", ToastKind::Info, cx);
        }
        self.adopt_gtk_bookmarks(list_gtk_bookmarks(), cx);
        self.known_folders = list_known_folders();
        cx.notify();
    }

    /// Shows `bookmarks` in the sidebar, and why a bookmarks file could not be read when the
    /// sidebar shows them.
    pub(super) fn adopt_gtk_bookmarks(
        &mut self,
        (bookmarks, error): (Vec<(String, PathBuf)>, Option<String>),
        cx: &mut Context<Self>,
    ) {
        self.gtk_bookmarks = bookmarks;
        if let Some(err) = error.filter(|_| self.settings.sync_gtk_bookmarks) {
            self.show_toast(err, ToastKind::Error, cx);
        }
    }

    /// Takes `settings` (reloaded from disk, or saved by another window) and redraws with
    /// them.
    pub fn adopt_settings(
        &mut self,
        settings: Arc<AppSettings>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The icon cache is keyed by icon name; the icon style only decides whether it is used.
        let icons_changed = self.settings.icon_theme != settings.icon_theme;
        // Restore turned on in another window: this window joins the session too.
        let restore_turned_on =
            settings.restore_tabs_on_startup && !self.settings.restore_tabs_on_startup;
        let restore_turned_off =
            !settings.restore_tabs_on_startup && self.settings.restore_tabs_on_startup;
        let sizes_changed = settings.calculate_folder_sizes != self.settings.calculate_folder_sizes;
        let hidden_changed = settings.show_hidden_files != self.settings.show_hidden_files;
        self.system_is_dark = system_prefers_dark_mode();
        super::favorites::sync_favorite_cursor(
            self.active_modal.as_mut(),
            &self.settings.pinned_folders,
            &settings.pinned_folders,
        );
        self.settings.clone_from(&settings);
        self.saved_settings = settings;
        // The analyzer's lists, like its treemap, follow the setting.
        if hidden_changed {
            self.rebuild_disk_views();
        }
        apply_theme(self.palette(), &self.settings, cx);
        window.set_rem_size(px(effective_rem_size(&self.settings)));
        if icons_changed {
            set_linux_icon_theme(&self.settings.icon_theme);
            self.invalidate_system_icons(cx);
        }
        if self.quicklook_open {
            self.preview_location = None;
            self.sync_preview_for_selection(cx);
        }
        if restore_turned_on {
            self.save_session(Some(window), cx);
        }
        // Off from another window or an edit of config.toml: the saved session goes, and a
        // window closing later must not write it back.
        if restore_turned_off {
            forget_all_window_sessions(cx);
        }
        if sizes_changed {
            self.apply_calculate_folder_sizes(cx);
        }
        cx.notify();
    }

    pub fn set_size_unit(&mut self, unit: SizeUnit, cx: &mut Context<Self>) {
        self.settings.size_unit = unit;
        self.save_settings(cx);
        cx.notify();
    }

    pub fn set_icon_style(&mut self, style: IconStyle, cx: &mut Context<Self>) {
        if self.settings.icon_style == style {
            return;
        }
        self.settings.icon_style = style;
        self.save_settings(cx);
        cx.notify();
    }

    pub fn set_default_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        self.settings.default_view_mode = mode;
        self.save_settings(cx);
        cx.notify();
    }

    pub fn hide_quick_access(&mut self, kind: KnownFolderKind, cx: &mut Context<Self>) {
        if self.settings.hide_quick_access(kind) && self.save_settings(cx) {
            self.show_toast(
                "Removed from Quick Access (restore anytime in Settings)",
                ToastKind::Info,
                cx,
            );
        }
    }

    pub fn toggle_quick_access(&mut self, kind: KnownFolderKind, cx: &mut Context<Self>) {
        self.settings.toggle_quick_access(kind);
        self.save_settings(cx);
        cx.notify();
    }

    pub fn reorder_quick_access(
        &mut self,
        from: KnownFolderKind,
        to: KnownFolderKind,
        cx: &mut Context<Self>,
    ) {
        if self
            .settings
            .reorder_quick_access(from, to, &self.known_folders)
        {
            self.save_settings(cx);
            cx.notify();
        }
    }

    pub fn reset_quick_access(&mut self, cx: &mut Context<Self>) {
        self.settings.reset_quick_access();
        self.save_settings(cx);
        cx.notify();
    }

    pub fn toggle_sidebar_section_collapsed(
        &mut self,
        section: SidebarSection,
        cx: &mut Context<Self>,
    ) {
        self.settings.toggle_sidebar_section_collapsed(section);
        self.save_settings(cx);
        cx.notify();
    }

    pub fn toggle_sidebar_section_visible(
        &mut self,
        section: SidebarSection,
        cx: &mut Context<Self>,
    ) {
        self.settings.toggle_sidebar_section_visible(section);
        self.save_settings(cx);
        cx.notify();
    }

    pub fn reorder_pinned_folder(&mut self, from: PathBuf, to: PathBuf, cx: &mut Context<Self>) {
        if self.settings.reorder_pinned_folder(&from, &to) {
            self.save_settings(cx);
            cx.notify();
        }
    }

    pub fn reorder_sidebar_section(
        &mut self,
        from: SidebarSection,
        to: SidebarSection,
        cx: &mut Context<Self>,
    ) {
        if self.settings.reorder_sidebar_section(from, to) {
            self.save_settings(cx);
            cx.notify();
        }
    }

    pub fn reset_sidebar_sections(&mut self, cx: &mut Context<Self>) {
        self.settings.reset_sidebar_sections();
        self.save_settings(cx);
        cx.notify();
    }
}
