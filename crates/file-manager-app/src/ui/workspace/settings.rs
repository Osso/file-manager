//! Appearance, sidebar, and application settings.

use super::*;

impl Workspace {
    pub fn pin_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.settings.pin_folder(path) {
            let _ = self.settings.save();
            self.set_toast_simple("Pinned folder to sidebar", ToastKind::Success, cx);
        }
    }

    pub fn unpin_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.settings.unpin_folder(path) {
            let _ = self.settings.save();
            cx.notify();
        }
    }

    pub fn refresh_volumes(&mut self, cx: &mut Context<Self>) {
        self.volumes = list_volumes();
        self.locked_luks_volumes = list_locked_luks_volumes();
        self.known_folders = list_known_folders();
        self.wsl_distros = list_wsl_distros();
        cx.notify();
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.settings.show_sidebar = !self.settings.show_sidebar;
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn toggle_inspector(&mut self, cx: &mut Context<Self>) {
        self.settings.show_inspector = !self.settings.show_inspector;
        let _ = self.settings.save();
        if self.settings.show_inspector {
            self.sync_preview_for_selection(cx);
        }
        cx.notify();
    }

    pub fn set_settings_category(&mut self, category: SettingsCategory, cx: &mut Context<Self>) {
        if self.settings_category != category {
            self.settings_category = category;
            cx.notify();
        }
    }

    pub fn open_settings_category(
        &mut self,
        category: SettingsCategory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_category = category;
        self.open_settings_modal(window, cx);
    }

    pub fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.system_is_dark = system_prefers_dark_mode();
        if self.settings.theme == ThemePreset::FilesSystem {
            let p = self.palette();
            apply_theme(p, &self.settings, cx);
            apply_backdrop_to_window(window, self.settings.window_backdrop, p.is_dark);
        }
        self.default_explorer_status = query_default_explorer_status();
        self.settings.start_minimized_with_windows = is_startup_prewarm_enabled();
        self.refresh_service_status(cx);
        self.context_menu = None;
        self.quicklook_open = false;
        self.stop_video_playback();
        self.global_search = None;
        self.global_search_subs.clear();
        self.bulk_rename = None;
        self.bulk_rename_subs.clear();
        self.command_palette = None;
        self.command_palette_subs.clear();
        self.active_modal = Some(ActiveModal::Settings);
        cx.notify();
    }

    pub(super) fn broadcast_appearance_sync(&self, cx: &Context<Self>) {
        if let Some(bus) = cx.try_global::<AppCommandBus>() {
            let _ = bus.tx.unbounded_send(AppCommand::SyncAppearance {
                theme: self.settings.theme,
                accent: self.settings.accent,
                backdrop: self.settings.window_backdrop,
                backdrop_opacity: self.settings.backdrop_opacity,
            });
        }
    }

    pub fn sync_appearance_from_sibling(
        &mut self,
        theme: ThemePreset,
        accent: AccentPreset,
        backdrop: WindowBackdrop,
        backdrop_opacity: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clamped_opacity = WindowBackdrop::clamp_opacity(backdrop_opacity);
        let changed = self.settings.theme != theme
            || self.settings.accent != accent
            || self.settings.window_backdrop != backdrop
            || self.settings.backdrop_opacity != clamped_opacity;
        if !changed {
            return;
        }
        self.system_is_dark = system_prefers_dark_mode();
        self.settings.theme = theme;
        self.settings.accent = accent;
        self.settings.window_backdrop = backdrop;
        self.settings.backdrop_opacity = clamped_opacity;
        let p = self.palette();
        apply_backdrop_to_window(window, backdrop, p.is_dark);
        cx.notify();
    }

    pub fn set_theme(&mut self, preset: ThemePreset, window: &mut Window, cx: &mut Context<Self>) {
        self.system_is_dark = system_prefers_dark_mode();
        self.settings.theme = preset;
        let _ = self.settings.save();
        let p = self.palette();
        apply_theme(p, &self.settings, cx);
        apply_backdrop_to_window(window, self.settings.window_backdrop, p.is_dark);
        self.broadcast_appearance_sync(cx);
        if self.settings.show_inspector || self.quicklook_open {
            self.preview_location = None;
            self.sync_preview_for_selection(cx);
        }
        cx.notify();
    }

    pub fn set_accent(&mut self, preset: AccentPreset, cx: &mut Context<Self>) {
        self.settings.accent = preset;
        let _ = self.settings.save();
        apply_theme(self.palette(), &self.settings, cx);
        self.broadcast_appearance_sync(cx);
        cx.notify();
    }

    pub fn set_window_backdrop(
        &mut self,
        backdrop: WindowBackdrop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.window_backdrop == backdrop {
            return;
        }
        self.settings.window_backdrop = backdrop;
        let _ = self.settings.save();
        let p = self.palette();
        apply_theme(p, &self.settings, cx);
        apply_backdrop_to_window(window, backdrop, p.is_dark);
        self.broadcast_appearance_sync(cx);
        cx.notify();
    }

    pub fn set_ui_scale_pct(
        &mut self,
        scale_pct: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clamped = scale_pct.clamp(75, 150);
        if self.settings.ui_scale_pct == clamped {
            return;
        }
        self.settings.ui_scale_pct = clamped;
        let _ = self.settings.save();
        let p = self.palette();
        apply_theme(p, &self.settings, cx);
        window.set_rem_size(px(effective_rem_size(&self.settings)));
        if let Some(bus) = cx.try_global::<AppCommandBus>() {
            let _ = bus.tx.unbounded_send(AppCommand::SyncUiScale(clamped));
        }
        cx.notify();
    }

    pub fn set_grid_item_size(&mut self, tile_px: u16, cx: &mut Context<Self>) {
        let clamped = tile_px.clamp(80, 180);
        if self.settings.grid_item_size == clamped {
            return;
        }
        self.settings.grid_item_size = clamped;
        let _ = self.settings.save();
        if let Some(bus) = cx.try_global::<AppCommandBus>() {
            let _ = bus.tx.unbounded_send(AppCommand::SyncGridItemSize(clamped));
        }
        cx.notify();
    }

    pub fn clear_custom_color_overrides(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.theme_file = None;
        self.settings.colors = ColorOverrides::default();
        self.effective_colors = ColorOverrides::default();
        self.theme_mode_override = None;
        self.active_theme_name = None;
        self.config_error = None;
        let _ = self.settings.save();
        let p = self.palette();
        apply_theme(p, &self.settings, cx);
        apply_backdrop_to_window(window, self.settings.window_backdrop, p.is_dark);
        self.request_config_reload(window, cx);
        self.set_toast_simple("Cleared custom [colors] / theme_file", ToastKind::Info, cx);
        cx.notify();
    }

    pub fn open_config_file(&mut self, cx: &mut Context<Self>) {
        match self.settings.ensure_config_file_exists() {
            Ok(path) => {
                let editor = self.settings.editor_command.clone();
                if open_in_editor(&path, &editor).is_err()
                    && let Err(err) = open_item(&path)
                {
                    self.set_toast_simple(
                        format!("Failed to open config.toml: {err}"),
                        ToastKind::Error,
                        cx,
                    );
                }
            }
            Err(err) => {
                self.set_toast_simple(err, ToastKind::Error, cx);
            }
        }
    }

    pub fn open_config_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = AppSettings::config_dir();
        let _ = std::fs::create_dir_all(&dir);
        self.close_modal(cx);
        self.open_new_tab(Location::local(dir), window, cx);
    }

    pub fn request_config_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bus) = cx.try_global::<AppCommandBus>() {
            let _ = bus.tx.unbounded_send(AppCommand::ReloadConfigFromDisk);
        } else {
            let loaded = AppSettings::load_with_diagnostics();
            self.apply_reloaded_config(loaded, window, cx);
        }
    }

    /// Applies a live-reloaded `config.toml` + `theme_file` snapshot without disrupting open tabs.
    /// If `config.toml` has a syntax error, retains the previous valid settings and shows a warning.
    pub fn apply_reloaded_config(
        &mut self,
        loaded: ConfigLoadResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ref err) = loaded.error
            && err.starts_with("config.toml:")
        {
            self.config_error = Some(err.clone());
            self.set_toast_simple(
                format!("Config syntax error (previous settings kept): {err}"),
                ToastKind::Error,
                cx,
            );
            cx.notify();
            return;
        }

        let prev_icon_theme = self.settings.icon_theme.clone();
        let prev_icon_style = self.settings.icon_style;
        self.system_is_dark = system_prefers_dark_mode();
        self.settings = loaded.settings;
        self.effective_colors = loaded.effective_colors;
        self.theme_mode_override = loaded.theme_mode_override;
        self.active_theme_name = loaded.theme_name;
        self.config_error = loaded.error.clone();

        let p = self.palette();
        apply_theme(p, &self.settings, cx);
        window.set_rem_size(px(effective_rem_size(&self.settings)));
        apply_backdrop_to_window(window, self.settings.window_backdrop, p.is_dark);

        if prev_icon_theme != self.settings.icon_theme
            || prev_icon_style != self.settings.icon_style
        {
            set_linux_icon_theme(&self.settings.icon_theme);
            self.system_icon_generation = self.system_icon_generation.wrapping_add(1);
            self.stale_gpu_images
                .extend(self.system_icons.clear_and_drain_images());
        }
        self.discovered_scripts = discover_directory_scripts(&AppSettings::scripts_dir());
        self.gtk_bookmarks = list_gtk_bookmarks();
        if self.settings.show_inspector || self.quicklook_open {
            self.preview_location = None;
            self.sync_preview_for_selection(cx);
        }
        if let Some(err) = loaded.error {
            self.set_toast_simple(err, ToastKind::Error, cx);
        } else {
            self.set_toast_simple("Reloaded config.toml", ToastKind::Info, cx);
        }
        cx.notify();
    }

    pub fn set_backdrop_opacity_from_position(
        &mut self,
        mouse_x: Pixels,
        start_drag: bool,
        cx: &mut Context<Self>,
    ) {
        if start_drag {
            self.backdrop_slider_dragging = true;
        }
        let Some(bounds) = self.backdrop_slider_bounds.get() else {
            return;
        };
        let width = f32::from(bounds.size.width).max(1.0);
        let rel = ((f32::from(mouse_x) - f32::from(bounds.origin.x)) / width).clamp(0.0, 1.0);
        let min = f32::from(WindowBackdrop::MIN_OPACITY);
        let max = f32::from(WindowBackdrop::MAX_OPACITY);
        let next = WindowBackdrop::clamp_opacity((min + rel * (max - min)).round() as u8);
        if self.settings.backdrop_opacity != next {
            self.settings.backdrop_opacity = next;
            apply_theme(self.palette(), &self.settings, cx);
            cx.notify();
        }
    }

    pub fn finish_backdrop_opacity_drag(&mut self, cx: &mut Context<Self>) {
        if self.backdrop_slider_dragging {
            self.backdrop_slider_dragging = false;
            let _ = self.settings.save();
            self.broadcast_appearance_sync(cx);
            cx.notify();
        }
    }

    pub fn nudge_backdrop_opacity(&mut self, delta: i16, cx: &mut Context<Self>) {
        let cur = i16::from(WindowBackdrop::clamp_opacity(
            self.settings.backdrop_opacity,
        ));
        let next = WindowBackdrop::clamp_opacity((cur + delta).clamp(
            i16::from(WindowBackdrop::MIN_OPACITY),
            i16::from(WindowBackdrop::MAX_OPACITY),
        ) as u8);
        if self.settings.backdrop_opacity != next {
            self.settings.backdrop_opacity = next;
            let _ = self.settings.save();
            apply_theme(self.palette(), &self.settings, cx);
            self.broadcast_appearance_sync(cx);
            cx.notify();
        }
    }

    pub fn set_size_unit(&mut self, unit: SizeUnit, cx: &mut Context<Self>) {
        self.settings.size_unit = unit;
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn set_icon_style(&mut self, style: IconStyle, cx: &mut Context<Self>) {
        if self.settings.icon_style == style {
            return;
        }
        self.settings.icon_style = style;
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn set_default_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        self.settings.default_view_mode = mode;
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn enable_default_file_manager(&mut self, cx: &mut Context<Self>) {
        match enable_default_explorer(self.settings.intercept_win_e) {
            Ok(()) => {
                self.settings.replace_default_explorer = true;
                let _ = self.settings.save();
                self.default_explorer_status = query_default_explorer_status();
                self.set_toast_simple(
                    "File Manager is now your default Windows file manager",
                    ToastKind::Success,
                    cx,
                );
            }
            Err(err) => self.set_toast_simple(err, ToastKind::Error, cx),
        }
    }

    pub fn restore_default_file_manager(&mut self, cx: &mut Context<Self>) {
        match restore_windows_explorer() {
            Ok(()) => {
                self.settings.replace_default_explorer = false;
                let _ = self.settings.save();
                self.default_explorer_status = query_default_explorer_status();
                self.set_toast_simple("Restored original Windows Explorer", ToastKind::Info, cx);
            }
            Err(err) => self.set_toast_simple(err, ToastKind::Error, cx),
        }
    }

    pub fn toggle_intercept_win_e(&mut self, cx: &mut Context<Self>) {
        let next = !self.settings.intercept_win_e;
        match set_win_e_interception(next) {
            Ok(()) => {
                self.settings.intercept_win_e = next;
                let _ = self.settings.save();
                self.default_explorer_status = query_default_explorer_status();
                self.set_toast_simple(
                    if next {
                        "Win+E shortcut now opens File Manager"
                    } else {
                        "Restored Windows Win+E shortcut"
                    },
                    if next {
                        ToastKind::Success
                    } else {
                        ToastKind::Info
                    },
                    cx,
                );
            }
            Err(err) => self.set_toast_simple(err, ToastKind::Error, cx),
        }
    }

    pub fn toggle_show_tabs(&mut self, cx: &mut Context<Self>) {
        self.settings.show_tabs = !self.settings.show_tabs;
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn set_win_e_new_window(&mut self, new_window: bool, cx: &mut Context<Self>) {
        if self.settings.win_e_new_window != new_window {
            self.settings.win_e_new_window = new_window;
            let _ = self.settings.save();
            cx.notify();
        }
    }

    pub fn toggle_show_brand_title(&mut self, cx: &mut Context<Self>) {
        self.settings.show_brand_title = !self.settings.show_brand_title;
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn hide_quick_access(&mut self, kind: KnownFolderKind, cx: &mut Context<Self>) {
        if self.settings.hide_quick_access(kind) {
            let _ = self.settings.save();
            self.set_toast_simple(
                "Removed from Quick Access (restore anytime in Settings)",
                ToastKind::Info,
                cx,
            );
        }
    }

    pub fn toggle_quick_access(&mut self, kind: KnownFolderKind, cx: &mut Context<Self>) {
        self.settings.toggle_quick_access(kind);
        let _ = self.settings.save();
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
            let _ = self.settings.save();
            cx.notify();
        }
    }

    pub fn reset_quick_access(&mut self, cx: &mut Context<Self>) {
        self.settings.reset_quick_access();
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn toggle_sidebar_section_collapsed(
        &mut self,
        section: SidebarSection,
        cx: &mut Context<Self>,
    ) {
        self.settings.toggle_sidebar_section_collapsed(section);
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn toggle_sidebar_section_visible(
        &mut self,
        section: SidebarSection,
        cx: &mut Context<Self>,
    ) {
        self.settings.toggle_sidebar_section_visible(section);
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn toggle_native_context_menu_default(&mut self, cx: &mut Context<Self>) {
        self.settings.native_context_menu_default = !self.settings.native_context_menu_default;
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn toggle_keep_running_in_background(&mut self, cx: &mut Context<Self>) {
        let next = !self.settings.keep_running_in_background;
        self.settings.keep_running_in_background = next;
        let _ = self.settings.save();
        if let Some(bus) = cx.try_global::<AppCommandBus>() {
            bus.keep_in_background.store(next, Ordering::Release);
            let _ = bus.tx.unbounded_send(AppCommand::SyncTrayEnabled(next));
        }
        cx.notify();
    }

    pub fn toggle_start_minimized_with_windows(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = !self.settings.start_minimized_with_windows;
        match set_startup_prewarm(next) {
            Ok(()) => {
                self.settings.start_minimized_with_windows = next;
                if next && !self.settings.keep_running_in_background {
                    self.settings.keep_running_in_background = true;
                    if let Some(bus) = cx.try_global::<AppCommandBus>() {
                        bus.keep_in_background.store(true, Ordering::Release);
                        let _ = bus.tx.unbounded_send(AppCommand::SyncTrayEnabled(true));
                    }
                }
                let _ = self.settings.save();
                self.show_toast(
                    if next {
                        "File Manager will pre-warm silently in the System Tray at Windows sign-in."
                    } else {
                        "Removed File Manager sign-in pre-warm entry."
                    },
                    ToastKind::Success,
                    window,
                    cx,
                );
            }
            Err(err) => {
                self.show_toast(err, ToastKind::Error, window, cx);
            }
        }
        cx.notify();
    }

    pub fn reorder_pinned_folder(&mut self, from: PathBuf, to: PathBuf, cx: &mut Context<Self>) {
        if self.settings.reorder_pinned_folder(&from, &to) {
            let _ = self.settings.save();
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
            let _ = self.settings.save();
            cx.notify();
        }
    }

    pub fn reset_sidebar_sections(&mut self, cx: &mut Context<Self>) {
        self.settings.reset_sidebar_sections();
        let _ = self.settings.save();
        cx.notify();
    }
}
