//! Process-wide IPC and workspace event dispatch.

use crate::{
    theme,
    ui::workspace::{AppCommand, QuitScope, Workspace},
    window_management::{
        ManagedWindow, WorkspaceWindowRequest, close_window, latest_window_geometry,
        open_workspace_window,
    },
};
use file_manager_core::{
    AppSettings, ConfigLoadResult, FileStamp, is_known_config_stamp, read_file_stamp,
    remember_config_stamp,
};
use file_manager_platform::{DirectoryWatcher, LaunchIntent, system_prefers_dark_mode};
use futures_channel::mpsc::UnboundedSender;
use gpui_kit::*;
use std::{cell::RefCell, rc::Rc};

pub(crate) enum AppEvent {
    ExternalIntent(LaunchIntent),
    Command(AppCommand),
    ConfigFileChanged,
    DesktopAccentChanged,
}

/// The resolved external theme file and its stamp when last loaded.
pub(crate) type ThemeFileStamp = Option<(std::path::PathBuf, Option<FileStamp>)>;

const MAX_CASCADE_STEPS: f32 = 6.0;
const CASCADE_STEP_PX: f32 = 28.0;

/// Watches `dir`, sending `ConfigFileChanged` on every change in it.
pub(crate) fn watch_config_folder(
    dir: std::path::PathBuf,
    tx: &UnboundedSender<AppEvent>,
) -> Result<DirectoryWatcher, String> {
    let tx = tx.clone();
    DirectoryWatcher::start(dir, move |_| {
        let _ = tx.unbounded_send(AppEvent::ConfigFileChanged);
    })
}

pub(crate) struct AppEventContext {
    pub(crate) windows: Rc<RefCell<Vec<ManagedWindow>>>,
    pub(crate) tx: UnboundedSender<AppEvent>,
    pub(crate) extra_theme_watcher: Rc<RefCell<Option<(std::path::PathBuf, DirectoryWatcher)>>>,
    pub(crate) last_theme_stamp: Rc<RefCell<ThemeFileStamp>>,
    pub(crate) themes_dir_watched: bool,
    /// The config and themes folder watchers, which stop when dropped: kept for the app's
    /// lifetime.
    pub(crate) _config_watchers: Vec<DirectoryWatcher>,
}

impl AppEventContext {
    pub(crate) fn dispatch(&self, event: AppEvent, cx: &mut App) {
        let live_windows = cx.windows();
        self.windows
            .borrow_mut()
            .retain(|w| live_windows.contains(&w.handle));
        match event {
            AppEvent::ConfigFileChanged => self.reload_config(false, cx),
            AppEvent::DesktopAccentChanged => self.refresh_accent(cx),
            AppEvent::ExternalIntent(intent) => self.route_external_intent(intent, cx),
            AppEvent::Command(command) => self.dispatch_command(command, cx),
        }
    }

    fn refresh_accent(&self, cx: &mut App) {
        if !theme::refresh_desktop_accent() {
            return;
        }
        if let Some(window) = self.windows.borrow().first() {
            let ws = window.workspace.read(cx);
            let settings = ws.settings.clone();
            theme::apply_theme(ws.palette(), &settings, cx);
        }
        cx.refresh_windows();
    }

    fn dispatch_command(&self, command: AppCommand, cx: &mut App) {
        match command {
            AppCommand::ReloadConfigFromDisk => self.reload_config(true, cx),
            AppCommand::SettingsSaved(settings) => {
                self.update_each_workspace(cx, |ws, window, cx| {
                    // Our own write skips the disk reload, including in the saving window.
                    if ws.config_notice.take().is_some() {
                        cx.notify();
                    }
                    if ws.settings != *settings {
                        ws.adopt_settings(settings.clone(), window, cx);
                    }
                });
            }
            AppCommand::TransferFinished { origin, folders } => {
                self.update_each_workspace(cx, |ws, window, cx| {
                    if window.window_handle().window_id() != origin {
                        ws.refresh_transfer_folders(&folders, cx);
                    }
                });
            }
            AppCommand::RequestQuit => self.request_quit(cx),
            AppCommand::CancelTransfersQuit(scope) => self.cancel_transfers_for_quit(scope, cx),
            AppCommand::TryForceQuit => self.try_force_quit(cx),
            AppCommand::CloseWindow(handle) => close_window(handle, &self.windows, cx),
            AppCommand::OpenNewWindow(path) => self.route_external_intent(
                LaunchIntent::OpenNewWindow {
                    location: Some((*path).clone()),
                    select_file: None,
                },
                cx,
            ),
        }
    }

    fn reload_config(&self, manual: bool, cx: &mut App) {
        // Skip File Manager's own saves and directory notifications caused by unrelated
        // files such as `session.json` or temp files in `~/.cache/wal/`.
        if !manual && self.config_files_unchanged() {
            return;
        }

        let loaded = crate::shortcuts::load_settings(cx);
        remember_config_stamp(loaded.stamp);
        *self.last_theme_stamp.borrow_mut() = loaded
            .resolved_theme_path
            .as_ref()
            .map(|p| (p.clone(), read_file_stamp(p)));
        let sys_dark = system_prefers_dark_mode();

        let can_apply = loaded.config_file_error().is_none();
        // A config that did not load keeps the previous theme, so its folder stays watched.
        let mut watch_error = None;
        if can_apply {
            watch_error = self.update_external_theme_watch(&loaded);
            let p = theme::resolve_palette_with_overrides(
                &loaded.settings,
                &loaded.effective_colors,
                loaded.theme_mode_override,
                sys_dark,
            );
            theme::apply_theme(p, &loaded.settings, cx);
        }
        self.update_each_workspace(cx, |ws, window, cx| {
            if can_apply {
                window.set_rem_size(px(theme::effective_rem_size(&loaded.settings)));
            }
            ws.apply_reloaded_config(loaded.clone(), window, cx);
            if let Some(err) = watch_error.clone() {
                ws.show_error_toast(err, cx);
            }
        });
    }

    /// Whether `config.toml` is as File Manager last read or wrote it, and the theme file as it
    /// was last read.
    fn config_files_unchanged(&self) -> bool {
        let theme_unchanged = match &*self.last_theme_stamp.borrow() {
            Some((p, stamp)) => read_file_stamp(p) == *stamp,
            None => true,
        };
        theme_unchanged && is_known_config_stamp(read_file_stamp(&AppSettings::config_path()))
    }

    /// Watches the folder of a `theme_file` kept outside the folders already watched, and stops
    /// watching an old one once the theme moved or went away. Returns why the folder cannot be
    /// watched.
    pub(crate) fn update_external_theme_watch(&self, loaded: &ConfigLoadResult) -> Option<String> {
        let cfg_dir = AppSettings::config_dir();
        let themes_dir = AppSettings::themes_dir();
        let external_dir = loaded
            .resolved_theme_path
            .as_ref()
            .and_then(|path| path.parent())
            .filter(|parent| {
                *parent != cfg_dir
                    && (!self.themes_dir_watched || *parent != themes_dir)
                    && parent.is_dir()
            });
        let Some(parent) = external_dir else {
            *self.extra_theme_watcher.borrow_mut() = None;
            return None;
        };
        let watched = self
            .extra_theme_watcher
            .borrow()
            .as_ref()
            .is_some_and(|(p, _)| p == parent);
        if watched {
            return None;
        }
        match watch_config_folder(parent.to_path_buf(), &self.tx) {
            Ok(w) => {
                *self.extra_theme_watcher.borrow_mut() = Some((parent.to_path_buf(), w));
                None
            }
            Err(err) => {
                *self.extra_theme_watcher.borrow_mut() = None;
                Some(format!("Theme edits will not reload: {err}"))
            }
        }
    }

    /// Another launch's intent: `OpenNewWindow` opens a window; anything else goes to the most
    /// recent window as a tab or navigation. With no window yet (the startup windows open
    /// asynchronously), the intent opens its own window; restoring saved windows is startup's
    /// job, and doing it again here opened every saved window twice.
    fn route_external_intent(&self, intent: LaunchIntent, cx: &mut App) {
        let target = if matches!(intent, LaunchIntent::OpenNewWindow { .. }) {
            None
        } else {
            self.windows
                .borrow()
                .last()
                .map(|w| (w.handle, w.workspace.clone()))
        };
        if let Some((handle, ws)) = target {
            update_workspace(handle, &ws, cx, |ws, window, cx| {
                ws.handle_external_intent(intent, window, cx);
            });
            return;
        }
        // Open an additional window inside this same warm GPUI process.
        let window_count = self.windows.borrow().len();
        let offset = (window_count as f32).min(MAX_CASCADE_STEPS) * CASCADE_STEP_PX;
        open_workspace_window(
            WorkspaceWindowRequest {
                config_load: self.new_window_config(cx),
                system_is_dark: system_prefers_dark_mode(),
                intent,
                session: None,
                startup_error: None,
                saved_geometry: latest_window_geometry(&self.windows, cx),
                cascade_offset: offset,
            },
            self.windows.clone(),
            cx,
        );
    }

    /// The settings a new window starts with: `config.toml` as on disk, or, when it does not
    /// parse, the settings the open windows kept at its reload (with the error, which the new
    /// window shows). Defaults would show a window without the pins and theme of the others.
    fn new_window_config(&self, cx: &mut App) -> ConfigLoadResult {
        let mut loaded = crate::shortcuts::load_settings(cx);
        if loaded.config_file_error().is_some()
            && let Some(open) = self.windows.borrow().last()
        {
            let ws = open.workspace.read(cx);
            loaded.settings = ws.settings.clone();
            loaded.effective_colors = ws.effective_colors.clone();
            loaded.theme_mode_override = ws.theme_mode_override;
            loaded.theme_name = ws.active_theme_name.clone();
        }
        loaded
    }

    /// Ctrl+Q: with no transfer running the app quits at once; otherwise one window asks,
    /// naming every window's running transfers together: the focused one (where Ctrl+Q was
    /// pressed), else the newest, never a picker. It is raised, so the question is seen.
    fn request_quit(&self, cx: &mut App) {
        let running = self.total_running_transfers(cx);
        if running == 0 {
            self.force_quit(cx);
            return;
        }
        let focused = cx.active_window();
        let Some((handle, ws)) = self
            .windows
            .borrow()
            .iter()
            .filter(|w| w.workspace.read(cx).file_picker.is_none())
            // The last of equals wins: without a focused window, the newest.
            .max_by_key(|w| Some(w.handle) == focused)
            .map(|w| (w.handle, w.workspace.clone()))
        else {
            return;
        };
        update_workspace(handle, &ws, cx, |ws, window, cx| {
            window.activate_window();
            ws.open_quit_transfers_prompt(running, QuitScope::App, cx);
        });
    }

    /// The confirmed quit: every window cancels its transfers; each window's quit then
    /// waits for its own workers to stop (see `Workspace::proceed_with_quit`).
    fn cancel_transfers_for_quit(&self, scope: QuitScope, cx: &mut App) {
        self.update_each_workspace(cx, |ws, window, cx| match scope {
            QuitScope::App => ws.begin_app_quit(window, cx),
            QuitScope::Window => {}
        });
    }

    /// A window whose transfers stopped asks to quit: the app quits only when no window
    /// has a transfer left, so no worker is cut off while it removes its `.part` file.
    fn try_force_quit(&self, cx: &mut App) {
        if self.total_running_transfers(cx) == 0 {
            self.force_quit(cx);
        }
    }

    fn force_quit(&self, cx: &mut App) {
        self.update_each_workspace(cx, |ws, window, cx| {
            ws.save_session_at_quit(window, cx);
        });
        cx.quit();
    }

    /// Running transfers across every open window (each window owns its own jobs).
    fn total_running_transfers(&self, cx: &App) -> usize {
        self.windows
            .borrow()
            .iter()
            .map(|w| w.workspace.read(cx).running_transfer_count())
            .sum()
    }

    /// Runs `f` on the workspace of every open window.
    fn update_each_workspace(
        &self,
        cx: &mut App,
        mut f: impl FnMut(&mut Workspace, &mut Window, &mut Context<Workspace>),
    ) {
        for (handle, ws) in self.window_workspaces() {
            update_workspace(handle, &ws, cx, &mut f);
        }
    }

    fn window_workspaces(&self) -> Vec<(AnyWindowHandle, Entity<Workspace>)> {
        self.windows
            .borrow()
            .iter()
            .map(|w| (w.handle, w.workspace.clone()))
            .collect()
    }
}

/// Runs `f` on workspace `ws` of window `handle`. `dispatch` drops closed windows first, so the
/// update fails only for a window that closed since, which has nothing left to update.
fn update_workspace(
    handle: AnyWindowHandle,
    ws: &Entity<Workspace>,
    cx: &mut App,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    let _closed = handle.update(cx, |_, window, cx| {
        ws.update(cx, |ws, cx| f(ws, window, cx))
    });
}
