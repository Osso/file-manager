//! Process-wide IPC, tray and workspace event dispatch.

use crate::{
    theme,
    ui::workspace::{AppCommand, Workspace},
    window_management::{
        ManagedWindow, WindowLifecycle, WorkspaceWindowRequest, latest_window_geometry,
        open_workspace_window, wake_managed_window,
    },
};
use file_manager_core::{AppSession, AppSettings, ConfigLoadResult};
use file_manager_platform::{
    DirectoryWatcher, LaunchIntent, TrayCommand, TrayIconGuard, is_window_visible_hwnd,
    show_and_focus_window_hwnd, start_system_tray, system_prefers_dark_mode,
};
use futures_channel::mpsc::UnboundedSender;
use gpui_kit::*;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(crate) enum AppEvent {
    ExternalIntent(LaunchIntent),
    Tray(TrayCommand),
    Command(AppCommand),
    ConfigFileChanged,
}

type FileStamp = (std::time::SystemTime, u64);
pub(crate) type ConfigFileStamps = (
    Option<FileStamp>,
    Option<(std::path::PathBuf, Option<FileStamp>)>,
);

pub(crate) fn read_file_stamp(path: &std::path::Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    Some((modified, meta.len()))
}

pub(crate) fn spawn_tray_if_needed(
    tray_guard: &Rc<RefCell<Option<TrayIconGuard>>>,
    app_ev_tx: &UnboundedSender<AppEvent>,
) {
    if tray_guard.borrow().is_some() {
        return;
    }
    let tx = app_ev_tx.clone();
    if let Some(guard) = start_system_tray(move |cmd| {
        let _ = tx.unbounded_send(AppEvent::Tray(cmd));
    }) {
        *tray_guard.borrow_mut() = Some(guard);
    }
}

const MAX_CASCADE_STEPS: f32 = 6.0;
const CASCADE_STEP_PX: f32 = 28.0;

type HiddenWindow = (AnyWindowHandle, Entity<Workspace>, isize, bool);

pub(crate) struct AppEventContext {
    pub(crate) windows: Rc<RefCell<Vec<ManagedWindow>>>,
    pub(crate) tray: Rc<RefCell<Option<TrayIconGuard>>>,
    pub(crate) tx: UnboundedSender<AppEvent>,
    pub(crate) force_quit: Arc<AtomicBool>,
    pub(crate) keep_bg: Arc<AtomicBool>,
    pub(crate) extra_theme_watcher: Rc<RefCell<Option<(std::path::PathBuf, DirectoryWatcher)>>>,
    pub(crate) last_config_stamps: Rc<RefCell<ConfigFileStamps>>,
    pub(crate) themes_dir_watched: bool,
}

impl AppEventContext {
    pub(crate) fn dispatch(&self, event: AppEvent, cx: &mut App) {
        let live_windows = cx.windows();
        self.windows
            .borrow_mut()
            .retain(|w| live_windows.contains(&w.handle));
        match event {
            AppEvent::ConfigFileChanged | AppEvent::Command(AppCommand::ReloadConfigFromDisk) => {
                self.reload_config(
                    matches!(event, AppEvent::Command(AppCommand::ReloadConfigFromDisk)),
                    cx,
                );
            }
            AppEvent::Command(AppCommand::SyncUiScale(scale_pct)) => {
                let targets = self.window_workspaces();
                for (handle, ws) in targets {
                    let _ = handle.update(cx, |_, window, cx| {
                        ws.update(cx, |ws, cx| {
                            ws.settings.ui_scale_pct = scale_pct;
                            let p = ws.palette();
                            theme::apply_theme(p, &ws.settings, cx);
                            window.set_rem_size(px(theme::effective_rem_size(&ws.settings)));
                            cx.notify();
                        });
                    });
                }
            }
            AppEvent::Command(AppCommand::SyncGridItemSize(tile_px)) => {
                let targets = self.window_workspaces();
                for (handle, ws) in targets {
                    let _ = handle.update(cx, |_, _, cx| {
                        ws.update(cx, |ws, cx| {
                            ws.settings.grid_item_size = tile_px;
                            cx.notify();
                        });
                    });
                }
            }
            AppEvent::Command(AppCommand::SyncTrayEnabled(enabled)) => {
                self.keep_bg.store(enabled, Ordering::Release);
                if enabled {
                    spawn_tray_if_needed(&self.tray, &self.tx);
                } else {
                    *self.tray.borrow_mut() = None;
                }
            }
            AppEvent::Command(AppCommand::SyncAppearance {
                theme,
                accent,
                backdrop,
                backdrop_opacity,
            }) => {
                let targets = self.window_workspaces();
                for (handle, ws) in targets {
                    let _ = handle.update(cx, |_, window, cx| {
                        ws.update(cx, |ws, cx| {
                            ws.sync_appearance_from_sibling(
                                theme,
                                accent,
                                backdrop,
                                backdrop_opacity,
                                window,
                                cx,
                            );
                        });
                    });
                }
            }
            AppEvent::Command(AppCommand::ForceQuit) | AppEvent::Tray(TrayCommand::Quit) => {
                self.force_quit.store(true, Ordering::Release);
                let first = self
                    .windows
                    .borrow()
                    .first()
                    .map(|w| (w.handle, w.workspace.clone()));
                if let Some((handle, ws)) = first {
                    let _ = handle.update(cx, |_, window, cx| {
                        ws.update(cx, |ws, _| ws.save_session(Some(window)));
                    });
                }
                *self.tray.borrow_mut() = None;
                cx.quit();
            }
            AppEvent::Tray(TrayCommand::ShowOrFocus) => {
                self.show_or_focus_window(cx);
            }
            AppEvent::Tray(TrayCommand::NewWindow) => {
                self.open_tray_window(cx);
            }
            AppEvent::ExternalIntent(intent) => {
                self.route_external_intent(intent, cx);
            }
        }
    }

    fn reload_config(&self, manual: bool, cx: &mut App) {
        let cfg_path = AppSettings::config_path();
        let cur_cfg_stamp = read_file_stamp(&cfg_path);
        if !manual {
            let prev = self.last_config_stamps.borrow();
            let theme_unchanged = match &prev.1 {
                Some((p, stamp)) => read_file_stamp(p) == *stamp,
                None => true,
            };
            // Skip directory notifications caused by unrelated files
            // such as `session.json` or temp files in `~/.cache/wal/`.
            if cur_cfg_stamp == prev.0 && theme_unchanged {
                return;
            }
        }

        let loaded = AppSettings::load_with_diagnostics();
        *self.last_config_stamps.borrow_mut() = (
            cur_cfg_stamp,
            loaded
                .resolved_theme_path
                .as_ref()
                .map(|p| (p.clone(), read_file_stamp(p))),
        );
        let sys_dark = system_prefers_dark_mode();
        self.update_external_theme_watch(&loaded);

        let is_config_syntax_err = loaded
            .error
            .as_deref()
            .is_some_and(|e| e.starts_with("config.toml:"));
        if !is_config_syntax_err {
            let p = theme::resolve_palette_with_overrides(
                &loaded.settings,
                &loaded.effective_colors,
                loaded.theme_mode_override,
                sys_dark,
            );
            theme::apply_theme(p, &loaded.settings, cx);
        }
        let targets = self.window_workspaces();
        for (handle, ws) in targets {
            let loaded_clone = loaded.clone();
            let _ = handle.update(cx, |_, window, cx| {
                if !is_config_syntax_err {
                    window.set_rem_size(px(theme::effective_rem_size(&loaded_clone.settings)));
                }
                ws.update(cx, |ws, cx| {
                    ws.apply_reloaded_config(loaded_clone, window, cx);
                });
            });
        }
    }

    fn update_external_theme_watch(&self, loaded: &ConfigLoadResult) {
        // Keep external `theme_file` parent directory watched if changed.
        let cfg_dir = AppSettings::config_dir();
        let themes_dir = AppSettings::themes_dir();
        if let Some(ref theme_path) = loaded.resolved_theme_path
            && let Some(parent) = theme_path.parent()
            && parent != cfg_dir
            && (!self.themes_dir_watched || parent != themes_dir)
            && parent.is_dir()
        {
            let needs_new = self
                .extra_theme_watcher
                .borrow()
                .as_ref()
                .is_none_or(|(p, _)| p != parent);
            if needs_new {
                let ext_tx = self.tx.clone();
                if let Ok(w) = DirectoryWatcher::start(parent.to_path_buf(), move |_| {
                    let _ = ext_tx.unbounded_send(AppEvent::ConfigFileChanged);
                }) {
                    *self.extra_theme_watcher.borrow_mut() = Some((parent.to_path_buf(), w));
                }
            }
        }
    }

    fn show_or_focus_window(&self, cx: &mut App) {
        let hidden = self
            .windows
            .borrow()
            .iter()
            .find(|w| !is_window_visible_hwnd(w.hwnd))
            .map(|w| (w.handle, w.workspace.clone(), w.hwnd, w.was_maximized.get()));
        if let Some((handle, ws, hwnd, was_max)) = hidden {
            let _ = wake_managed_window(handle, ws, hwnd, was_max, None, cx);
        } else if let Some((handle, hwnd, was_max)) = self
            .windows
            .borrow()
            .last()
            .map(|w| (w.handle, w.hwnd, w.was_maximized.get()))
        {
            let _ = handle.update(cx, |_, window, _| {
                window.activate_window();
                show_and_focus_window_hwnd(hwnd, was_max);
            });
        } else {
            let loaded = AppSettings::load_with_diagnostics();
            let saved = AppSession::load();
            let geom = saved.as_ref().and_then(|s| s.window);
            let session = if loaded.settings.restore_tabs_on_startup {
                saved
            } else {
                None
            };
            open_workspace_window(
                WorkspaceWindowRequest {
                    config_load: loaded,
                    system_is_dark: system_prefers_dark_mode(),
                    intent: LaunchIntent::OpenDefault,
                    session,
                    saved_geometry: geom,
                    start_hidden: false,
                    cascade_offset: 0.0,
                },
                WindowLifecycle {
                    windows: self.windows.clone(),
                    tray_guard: self.tray.clone(),
                    force_quit: self.force_quit.clone(),
                    keep_in_background: self.keep_bg.clone(),
                },
                cx,
            );
        }
    }

    fn open_tray_window(&self, cx: &mut App) {
        let (hidden, visible_count) = self.hidden_window_and_visible_count();
        if visible_count == 0
            && let Some((handle, ws, hwnd, was_max)) = hidden
        {
            let _ = wake_managed_window(handle, ws, hwnd, was_max, None, cx);
        } else {
            let loaded = AppSettings::load_with_diagnostics();
            let offset = (visible_count as f32).min(MAX_CASCADE_STEPS) * CASCADE_STEP_PX;
            let geom = latest_window_geometry(&self.windows, cx);
            open_workspace_window(
                WorkspaceWindowRequest {
                    config_load: loaded,
                    system_is_dark: system_prefers_dark_mode(),
                    intent: LaunchIntent::OpenDefault,
                    session: None,
                    saved_geometry: geom,
                    start_hidden: false,
                    cascade_offset: offset,
                },
                WindowLifecycle {
                    windows: self.windows.clone(),
                    tray_guard: self.tray.clone(),
                    force_quit: self.force_quit.clone(),
                    keep_in_background: self.keep_bg.clone(),
                },
                cx,
            );
        }
    }

    fn route_external_intent(&self, intent: LaunchIntent, cx: &mut App) {
        if matches!(intent, LaunchIntent::StartBackground) {
            return;
        }
        let (hidden, visible_count) = self.hidden_window_and_visible_count();

        // Fast path #1: wake an existing pre-warmed hidden window (~15 ms).
        if let Some((handle, ws, hwnd, was_max)) = hidden
            && (visible_count == 0 || matches!(intent, LaunchIntent::OpenNewWindow { .. }))
            && wake_managed_window(handle, ws, hwnd, was_max, Some(intent.clone()), cx)
        {
            return;
        }

        // Fast path #2: open an additional window inside this same warm
        // GPUI process (~30 ms, sharing DX12 GPU & DirectWrite fonts).
        if matches!(intent, LaunchIntent::OpenNewWindow { .. }) {
            let loaded = AppSettings::load_with_diagnostics();
            let offset = (visible_count as f32).min(MAX_CASCADE_STEPS) * CASCADE_STEP_PX;
            let geom = latest_window_geometry(&self.windows, cx);
            open_workspace_window(
                WorkspaceWindowRequest {
                    config_load: loaded,
                    system_is_dark: system_prefers_dark_mode(),
                    intent,
                    session: None,
                    saved_geometry: geom,
                    start_hidden: false,
                    cascade_offset: offset,
                },
                WindowLifecycle {
                    windows: self.windows.clone(),
                    tray_guard: self.tray.clone(),
                    force_quit: self.force_quit.clone(),
                    keep_in_background: self.keep_bg.clone(),
                },
                cx,
            );
            return;
        }

        // Fast path #3: forward into the active visible window as a tab/navigation.
        let target = self
            .windows
            .borrow()
            .iter()
            .rev()
            .find(|w| is_window_visible_hwnd(w.hwnd))
            .map(|w| (w.handle, w.workspace.clone(), w.hwnd, w.was_maximized.get()));
        if let Some((handle, ws, hwnd, was_max)) = target {
            let _ = handle.update(cx, |_, window, cx| {
                window.activate_window();
                show_and_focus_window_hwnd(hwnd, was_max);
                ws.update(cx, |ws, cx| {
                    ws.handle_external_intent(intent, window, cx);
                });
            });
        } else {
            let loaded = AppSettings::load_with_diagnostics();
            let saved = AppSession::load();
            let geom = saved.as_ref().and_then(|s| s.window);
            let session = if loaded.settings.restore_tabs_on_startup {
                saved
            } else {
                None
            };
            open_workspace_window(
                WorkspaceWindowRequest {
                    config_load: loaded,
                    system_is_dark: system_prefers_dark_mode(),
                    intent,
                    session,
                    saved_geometry: geom,
                    start_hidden: false,
                    cascade_offset: 0.0,
                },
                WindowLifecycle {
                    windows: self.windows.clone(),
                    tray_guard: self.tray.clone(),
                    force_quit: self.force_quit.clone(),
                    keep_in_background: self.keep_bg.clone(),
                },
                cx,
            );
        }
    }
    fn window_workspaces(&self) -> Vec<(AnyWindowHandle, Entity<Workspace>)> {
        self.windows
            .borrow()
            .iter()
            .map(|w| (w.handle, w.workspace.clone()))
            .collect()
    }
    fn hidden_window_and_visible_count(&self) -> (Option<HiddenWindow>, usize) {
        let list = self.windows.borrow();
        let hidden = list
            .iter()
            .find(|w| !is_window_visible_hwnd(w.hwnd))
            .map(|w| (w.handle, w.workspace.clone(), w.hwnd, w.was_maximized.get()));
        let vis = list
            .iter()
            .filter(|w| is_window_visible_hwnd(w.hwnd))
            .count();
        (hidden, vis)
    }
}
