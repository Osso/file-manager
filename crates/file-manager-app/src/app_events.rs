//! Process-wide IPC and workspace event dispatch.

use crate::{
    theme,
    ui::workspace::{AppCommand, Workspace},
    window_management::{
        ManagedWindow, WorkspaceWindowRequest, latest_window_geometry, open_workspace_window,
    },
};
use file_manager_core::{AppSession, AppSettings, ConfigLoadResult};
use file_manager_platform::{DirectoryWatcher, LaunchIntent, system_prefers_dark_mode};
use futures_channel::mpsc::UnboundedSender;
use gpui_kit::*;
use std::{cell::RefCell, rc::Rc};

pub(crate) enum AppEvent {
    ExternalIntent(LaunchIntent),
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

const MAX_CASCADE_STEPS: f32 = 6.0;
const CASCADE_STEP_PX: f32 = 28.0;

pub(crate) struct AppEventContext {
    pub(crate) windows: Rc<RefCell<Vec<ManagedWindow>>>,
    pub(crate) tx: UnboundedSender<AppEvent>,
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
            AppEvent::Command(AppCommand::SyncInterfaceSize(size)) => {
                let targets = self.window_workspaces();
                for (handle, ws) in targets {
                    let _ = handle.update(cx, |_, window, cx| {
                        ws.update(cx, |ws, cx| {
                            ws.settings.interface_size = size;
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
            AppEvent::Command(AppCommand::SyncAppearance { theme, accent }) => {
                let targets = self.window_workspaces();
                for (handle, ws) in targets {
                    let _ = handle.update(cx, |_, _, cx| {
                        ws.update(cx, |ws, cx| {
                            ws.sync_appearance_from_sibling(theme, accent, cx);
                        });
                    });
                }
            }
            AppEvent::Command(AppCommand::ForceQuit) => {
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
                cx.quit();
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
                match DirectoryWatcher::start(parent.to_path_buf(), move |_| {
                    let _ = ext_tx.unbounded_send(AppEvent::ConfigFileChanged);
                }) {
                    Ok(w) => {
                        *self.extra_theme_watcher.borrow_mut() = Some((parent.to_path_buf(), w));
                    }
                    Err(err) => eprintln!("{err}"),
                }
            }
        }
    }

    fn route_external_intent(&self, intent: LaunchIntent, cx: &mut App) {
        let window_count = self.windows.borrow().len();

        // Open an additional window inside this same warm GPUI process.
        if matches!(intent, LaunchIntent::OpenNewWindow { .. }) {
            let loaded = AppSettings::load_with_diagnostics();
            let offset = (window_count as f32).min(MAX_CASCADE_STEPS) * CASCADE_STEP_PX;
            let geom = latest_window_geometry(&self.windows, cx);
            open_workspace_window(
                WorkspaceWindowRequest {
                    config_load: loaded,
                    system_is_dark: system_prefers_dark_mode(),
                    intent,
                    session: None,
                    saved_geometry: geom,
                    cascade_offset: offset,
                },
                self.windows.clone(),
                cx,
            );
            return;
        }

        // Forward into the most recent window as a tab/navigation.
        let target = self
            .windows
            .borrow()
            .last()
            .map(|w| (w.handle, w.workspace.clone()));
        if let Some((handle, ws)) = target {
            let _ = handle.update(cx, |_, window, cx| {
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
                    cascade_offset: 0.0,
                },
                self.windows.clone(),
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
}
