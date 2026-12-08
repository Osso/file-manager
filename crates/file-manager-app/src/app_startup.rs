//! Application startup, configuration watches, IPC and event dispatch.

use crate::ui::workspace::{
    AppCommand, AppCommandBus, CancelOrDismiss, CloseTab, CopySelected, CreateNewFolder,
    CutSelected, DeletePermanent, DeleteToTrash, FocusAddressBar, FocusFilter, GoBack, GoForward,
    GoUp, NewTab, NextTab, OpenBulkRename, OpenCommandPalette, OpenGlobalSearch, OpenSettings,
    PasteItems, PrevTab, Quit, RedoActionCmd, RefreshPane, RenameSelected, SelectAllItems,
    SwitchActivePane, ToggleHiddenFiles, ToggleInspector, ToggleSidebar, ToggleSplitPane,
    UndoActionCmd, Workspace,
};
use crate::{
    app_assets::FileManagerAssets,
    cli_args::{extract_shell_folder_open_arg, take_standalone_arg},
    theme,
    window_management::{
        ManagedWindow, WindowLifecycle, WorkspaceWindowRequest, latest_window_geometry,
        open_workspace_window, wake_managed_window,
    },
};
use file_manager_core::{AppSession, AppSettings, is_recent_self_save};
use file_manager_platform::{
    DefaultExplorerStatus, DirectoryWatcher, LaunchIntent, TrayCommand, TrayIconGuard,
    delegate_to_windows_explorer, enable_default_explorer, ensure_win_e_daemon_running,
    is_app_instance_running, is_window_visible_hwnd, parse_cli_args, query_default_explorer_status,
    restore_windows_explorer, run_win_e_daemon, show_and_focus_window_hwnd,
    start_single_instance_server, start_system_tray, stop_win_e_daemon, system_prefers_dark_mode,
    try_forward_to_running_instance, try_navigate_foreground_windows_explorer,
};
use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::StreamExt as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

enum AppEvent {
    ExternalIntent(LaunchIntent),
    Tray(TrayCommand),
    Command(AppCommand),
    ConfigFileChanged,
}

type FileStamp = (std::time::SystemTime, u64);
type ConfigFileStamps = (
    Option<FileStamp>,
    Option<(std::path::PathBuf, Option<FileStamp>)>,
);

fn read_file_stamp(path: &std::path::Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    Some((modified, meta.len()))
}

fn spawn_tray_if_needed(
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

pub(crate) fn run() {
    let mut raw_args: Vec<String> = std::env::args().skip(1).collect();
    let mut standalone = take_standalone_arg(&mut raw_args);
    let mut is_dev_or_standalone = cfg!(debug_assertions) || standalone;

    // If the user explicitly opened native Windows File Explorer (`CabinetWClass`) and
    // double-clicked a subfolder or drive inside it while File Manager is registered as the default
    // file manager, navigate that active Windows Explorer tab in-place instead of hijacking into
    // File Manager. Desktop (`Progman`/`WorkerW`), Win+E, browsers, and other apps still open File Manager.
    if !standalone
        && let Some(shell_target) = extract_shell_folder_open_arg(&raw_args)
        && try_navigate_foreground_windows_explorer(shell_target)
    {
        return;
    }

    let (launch_intent, force_new_window) = parse_cli_args(&raw_args);
    if matches!(launch_intent, LaunchIntent::FilePicker(_)) {
        // File Picker mode runs as an isolated dialog process so portal/CLI callers block
        // until the user selects path(s) or cancels, without touching session or tray state.
        standalone = true;
        is_dev_or_standalone = true;
    }

    match &launch_intent {
        LaunchIntent::RunWinEDaemon => {
            if let Err(err) = run_win_e_daemon() {
                eprintln!("Win+E daemon failed: {err}");
                std::process::exit(1);
            }
            return;
        }
        LaunchIntent::StopWinEDaemon => {
            stop_win_e_daemon();
            return;
        }
        LaunchIntent::RestoreDefaultExplorer => {
            if let Err(err) = restore_windows_explorer() {
                eprintln!("Failed to restore Windows Explorer: {err}");
                std::process::exit(1);
            }
            let mut settings = AppSettings::load();
            settings.replace_default_explorer = false;
            let _ = settings.save();
            return;
        }
        LaunchIntent::EnableDefaultExplorer { intercept_win_e } => {
            if let Err(err) = enable_default_explorer(*intercept_win_e) {
                eprintln!("Failed to enable File Manager as default file manager: {err}");
                std::process::exit(1);
            }
            let mut settings = AppSettings::load();
            settings.replace_default_explorer = true;
            settings.intercept_win_e = *intercept_win_e;
            let _ = settings.save();
            return;
        }
        LaunchIntent::DelegateToWindowsExplorer(target) => {
            let _ = delegate_to_windows_explorer(target);
            return;
        }
        LaunchIntent::StartBackground => {
            // Never launch a duplicate pre-warmed background instance.
            if is_app_instance_running() {
                return;
            }
        }
        _ => {}
    }

    let initial_config = AppSettings::load_with_diagnostics();
    let initial_settings = initial_config.settings.clone();
    let start_hidden = matches!(launch_intent, LaunchIntent::StartBackground);
    let open_new_window_for_default = !standalone
        && matches!(launch_intent, LaunchIntent::OpenDefault)
        && initial_settings.should_win_e_open_new_window()
        && is_app_instance_running();
    let effective_new_window = force_new_window || open_new_window_for_default;

    // Always try forwarding to an already-running (or pre-warmed tray) File Manager GPUI process
    // over Named Pipe (<1 ms) — even for new windows — so we reuse its warm DX12 GPU context.
    // Skipped under `--standalone`; debug (`cargo run`) uses its own isolated dev pipe so it never
    // accidentally wakes up an installed release File Manager.
    if !start_hidden && !standalone {
        let forward_intent = if effective_new_window {
            launch_intent.clone().into_new_window()
        } else {
            launch_intent.clone()
        };
        if try_forward_to_running_instance(&forward_intent) {
            return;
        }
    }

    let (app_ev_tx, mut app_ev_rx) = unbounded::<AppEvent>();
    let ipc_ev_tx = app_ev_tx.clone();
    let _single_instance_guard = if standalone {
        None
    } else {
        Some(start_single_instance_server(move |intent| {
            let _ = ipc_ev_tx.unbounded_send(AppEvent::ExternalIntent(intent));
        }))
    };

    // Ensure the Win+E daemon in the background so it adds 0 ms to cold start.
    // Never touch the installed Win+E daemon from a `cargo run` dev build or `--standalone` test.
    if initial_settings.intercept_win_e && !is_dev_or_standalone {
        let replace_default = initial_settings.replace_default_explorer;
        std::thread::Builder::new()
            .name("file-manager-win-e-ensure".to_string())
            .spawn(move || {
                if (replace_default
                    || query_default_explorer_status() == DefaultExplorerStatus::Enabled)
                    && let Ok(exe) = std::env::current_exe()
                {
                    let _ = ensure_win_e_daemon_running(&exe);
                }
            })
            .ok();
    }

    let saved_session = AppSession::load();
    let initial_window_geom = saved_session.as_ref().and_then(|s| s.window);
    let initial_session = if initial_settings.restore_tabs_on_startup && !effective_new_window {
        saved_session
    } else {
        None
    };
    let system_is_dark = system_prefers_dark_mode();

    gpui_kit::application()
        .with_assets(FileManagerAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let initial_palette = theme::resolve_palette_with_overrides(
                &initial_config.settings,
                &initial_config.effective_colors,
                initial_config.theme_mode_override,
                system_is_dark,
            );
            theme::apply_theme(initial_palette, &initial_config.settings, cx);

            // Live-reload watcher on `<config_dir>` (and optional external `theme_file` dir)
            // so editing `config.toml` or running pywal/matugen updates every open window live.
            let mut config_watchers: Vec<DirectoryWatcher> = Vec::new();
            let config_dir = AppSettings::config_dir();
            let _ = std::fs::create_dir_all(&config_dir);
            let cfg_tx = app_ev_tx.clone();
            if let Ok(w) = DirectoryWatcher::start(config_dir.clone(), move |_| {
                if !is_recent_self_save(700) {
                    let _ = cfg_tx.unbounded_send(AppEvent::ConfigFileChanged);
                }
            }) {
                config_watchers.push(w);
            }
            let themes_dir = AppSettings::themes_dir();
            let mut themes_dir_watched = false;
            if themes_dir.is_dir() {
                let theme_tx = app_ev_tx.clone();
                if let Ok(w) = DirectoryWatcher::start(themes_dir.clone(), move |_| {
                    let _ = theme_tx.unbounded_send(AppEvent::ConfigFileChanged);
                }) {
                    config_watchers.push(w);
                    themes_dir_watched = true;
                }
            }
            let extra_theme_watcher: Rc<RefCell<Option<(std::path::PathBuf, DirectoryWatcher)>>> =
                Rc::new(RefCell::new(None));
            if let Some(ref theme_path) = initial_config.resolved_theme_path
                && let Some(parent) = theme_path.parent()
                && parent != config_dir
                && (!themes_dir_watched || parent != themes_dir)
                && parent.is_dir()
            {
                let ext_tx = app_ev_tx.clone();
                if let Ok(w) = DirectoryWatcher::start(parent.to_path_buf(), move |_| {
                    let _ = ext_tx.unbounded_send(AppEvent::ConfigFileChanged);
                }) {
                    *extra_theme_watcher.borrow_mut() = Some((parent.to_path_buf(), w));
                }
            }
            let last_config_stamps: Rc<RefCell<ConfigFileStamps>> = Rc::new(RefCell::new((
                read_file_stamp(&AppSettings::config_path()),
                initial_config
                    .resolved_theme_path
                    .as_ref()
                    .map(|p| (p.clone(), read_file_stamp(p))),
            )));
            let _config_watchers_guard = config_watchers;

            let (cmd_tx, mut cmd_rx) = unbounded::<AppCommand>();
            let force_quit = Arc::new(AtomicBool::new(false));
            let keep_in_background = Arc::new(AtomicBool::new(
                initial_settings.keep_running_in_background && !is_dev_or_standalone,
            ));
            cx.set_global(AppCommandBus {
                tx: cmd_tx,
                force_quit: force_quit.clone(),
                keep_in_background: keep_in_background.clone(),
            });

            let cmd_forward_tx = app_ev_tx.clone();
            cx.spawn(async move |_| {
                while let Some(cmd) = cmd_rx.next().await {
                    if cmd_forward_tx
                        .unbounded_send(AppEvent::Command(cmd))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();

            cx.bind_keys([
                KeyBinding::new("ctrl-t", NewTab, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-w", CloseTab, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-tab", NextTab, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-shift-tab", PrevTab, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-\\", ToggleSplitPane, Some("FileManagerWorkspace")),
                KeyBinding::new("f3", ToggleSplitPane, Some("FileManagerWorkspace")),
                KeyBinding::new(
                    "ctrl-shift-s",
                    SwitchActivePane,
                    Some("FileManagerWorkspace"),
                ),
                KeyBinding::new("ctrl-l", FocusAddressBar, Some("FileManagerWorkspace")),
                KeyBinding::new("alt-d", FocusAddressBar, Some("FileManagerWorkspace")),
                KeyBinding::new("alt-left", GoBack, Some("FileManagerWorkspace")),
                KeyBinding::new("alt-right", GoForward, Some("FileManagerWorkspace")),
                KeyBinding::new("alt-up", GoUp, Some("FileManagerWorkspace")),
                KeyBinding::new("f5", RefreshPane, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-r", RefreshPane, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-f", FocusFilter, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-k", OpenGlobalSearch, Some("FileManagerWorkspace")),
                KeyBinding::new(
                    "ctrl-shift-p",
                    OpenCommandPalette,
                    Some("FileManagerWorkspace"),
                ),
                KeyBinding::new("ctrl-shift-r", OpenBulkRename, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-b", ToggleSidebar, Some("FileManagerWorkspace")),
                KeyBinding::new("alt-p", ToggleInspector, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-h", ToggleHiddenFiles, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-a", SelectAllItems, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-c", CopySelected, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-x", CutSelected, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-v", PasteItems, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-z", UndoActionCmd, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-y", RedoActionCmd, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-shift-z", RedoActionCmd, Some("FileManagerWorkspace")),
                KeyBinding::new(
                    "ctrl-shift-n",
                    CreateNewFolder,
                    Some("FileManagerWorkspace"),
                ),
                KeyBinding::new("f2", RenameSelected, Some("FileManagerWorkspace")),
                KeyBinding::new("delete", DeleteToTrash, Some("FileManagerWorkspace")),
                KeyBinding::new(
                    "shift-delete",
                    DeletePermanent,
                    Some("FileManagerWorkspace"),
                ),
                KeyBinding::new("ctrl-,", OpenSettings, Some("FileManagerWorkspace")),
                KeyBinding::new("escape", CancelOrDismiss, Some("FileManagerWorkspace")),
                KeyBinding::new("ctrl-q", Quit, Some("FileManagerWorkspace")),
            ]);

            let windows: Rc<RefCell<Vec<ManagedWindow>>> = Rc::new(RefCell::new(Vec::new()));
            let tray_guard: Rc<RefCell<Option<TrayIconGuard>>> = Rc::new(RefCell::new(None));

            if (initial_settings.keep_running_in_background || start_hidden)
                && !is_dev_or_standalone
            {
                spawn_tray_if_needed(&tray_guard, &app_ev_tx);
            }

            open_workspace_window(
                WorkspaceWindowRequest {
                    config_load: initial_config,
                    system_is_dark,
                    intent: launch_intent,
                    session: initial_session,
                    saved_geometry: initial_window_geom,
                    start_hidden,
                    cascade_offset: 0.0,
                },
                WindowLifecycle {
                    windows: windows.clone(),
                    tray_guard: tray_guard.clone(),
                    force_quit: force_quit.clone(),
                    keep_in_background: keep_in_background.clone(),
                },
                cx,
            );

            // Process-wide event loop handling IPC wakeups (Win+E / Explorer), System Tray actions,
            // and multi-window creation inside this single warm GPUI process.
            let ev_windows = windows.clone();
            let ev_tray = tray_guard.clone();
            let ev_tx = app_ev_tx.clone();
            let ev_force_quit = force_quit.clone();
            let ev_keep_bg = keep_in_background.clone();
            let ev_extra_theme_watcher = extra_theme_watcher.clone();
            let ev_last_config_stamps = last_config_stamps.clone();
            cx.spawn(async move |cx| {
                while let Some(event) = app_ev_rx.next().await {
                    cx.update(|cx| {
                        // Drop any closed window handles before routing events.
                        let live_windows = cx.windows();
                        ev_windows
                            .borrow_mut()
                            .retain(|w| live_windows.contains(&w.handle));

                        match event {
                            AppEvent::ConfigFileChanged
                            | AppEvent::Command(AppCommand::ReloadConfigFromDisk) => {
                                let manual = matches!(
                                    event,
                                    AppEvent::Command(AppCommand::ReloadConfigFromDisk)
                                );
                                let cfg_path = AppSettings::config_path();
                                let cur_cfg_stamp = read_file_stamp(&cfg_path);
                                if !manual {
                                    let prev = ev_last_config_stamps.borrow();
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
                                *ev_last_config_stamps.borrow_mut() = (
                                    cur_cfg_stamp,
                                    loaded
                                        .resolved_theme_path
                                        .as_ref()
                                        .map(|p| (p.clone(), read_file_stamp(p))),
                                );
                                let sys_dark = system_prefers_dark_mode();
                                // Keep external `theme_file` parent directory watched if changed.
                                let cfg_dir = AppSettings::config_dir();
                                let themes_dir = AppSettings::themes_dir();
                                if let Some(ref theme_path) = loaded.resolved_theme_path
                                    && let Some(parent) = theme_path.parent()
                                    && parent != cfg_dir
                                    && (!themes_dir_watched || parent != themes_dir)
                                    && parent.is_dir()
                                {
                                    let needs_new = ev_extra_theme_watcher
                                        .borrow()
                                        .as_ref()
                                        .is_none_or(|(p, _)| p != parent);
                                    if needs_new {
                                        let ext_tx = ev_tx.clone();
                                        if let Ok(w) = DirectoryWatcher::start(
                                            parent.to_path_buf(),
                                            move |_| {
                                                let _ = ext_tx
                                                    .unbounded_send(AppEvent::ConfigFileChanged);
                                            },
                                        ) {
                                            *ev_extra_theme_watcher.borrow_mut() =
                                                Some((parent.to_path_buf(), w));
                                        }
                                    }
                                }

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
                                let targets: Vec<(AnyWindowHandle, Entity<Workspace>)> = ev_windows
                                    .borrow()
                                    .iter()
                                    .map(|w| (w.handle, w.workspace.clone()))
                                    .collect();
                                for (handle, ws) in targets {
                                    let loaded_clone = loaded.clone();
                                    let _ = handle.update(cx, |_, window, cx| {
                                        if !is_config_syntax_err {
                                            window.set_rem_size(px(theme::effective_rem_size(
                                                &loaded_clone.settings,
                                            )));
                                        }
                                        ws.update(cx, |ws, cx| {
                                            ws.apply_reloaded_config(loaded_clone, window, cx);
                                        });
                                    });
                                }
                            }
                            AppEvent::Command(AppCommand::SyncUiScale(scale_pct)) => {
                                let targets: Vec<(AnyWindowHandle, Entity<Workspace>)> = ev_windows
                                    .borrow()
                                    .iter()
                                    .map(|w| (w.handle, w.workspace.clone()))
                                    .collect();
                                for (handle, ws) in targets {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        ws.update(cx, |ws, cx| {
                                            ws.settings.ui_scale_pct = scale_pct;
                                            let p = ws.palette();
                                            theme::apply_theme(p, &ws.settings, cx);
                                            window.set_rem_size(px(theme::effective_rem_size(
                                                &ws.settings,
                                            )));
                                            cx.notify();
                                        });
                                    });
                                }
                            }
                            AppEvent::Command(AppCommand::SyncGridItemSize(tile_px)) => {
                                let targets: Vec<(AnyWindowHandle, Entity<Workspace>)> = ev_windows
                                    .borrow()
                                    .iter()
                                    .map(|w| (w.handle, w.workspace.clone()))
                                    .collect();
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
                                ev_keep_bg.store(enabled, Ordering::Release);
                                if enabled {
                                    spawn_tray_if_needed(&ev_tray, &ev_tx);
                                } else {
                                    *ev_tray.borrow_mut() = None;
                                }
                            }
                            AppEvent::Command(AppCommand::SyncAppearance {
                                theme,
                                accent,
                                backdrop,
                                backdrop_opacity,
                            }) => {
                                let targets: Vec<(AnyWindowHandle, Entity<Workspace>)> = ev_windows
                                    .borrow()
                                    .iter()
                                    .map(|w| (w.handle, w.workspace.clone()))
                                    .collect();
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
                            AppEvent::Command(AppCommand::ForceQuit)
                            | AppEvent::Tray(TrayCommand::Quit) => {
                                ev_force_quit.store(true, Ordering::Release);
                                let first = ev_windows
                                    .borrow()
                                    .first()
                                    .map(|w| (w.handle, w.workspace.clone()));
                                if let Some((handle, ws)) = first {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        ws.update(cx, |ws, _| ws.save_session(Some(window)));
                                    });
                                }
                                *ev_tray.borrow_mut() = None;
                                cx.quit();
                            }
                            AppEvent::Tray(TrayCommand::ShowOrFocus) => {
                                let hidden = ev_windows
                                    .borrow()
                                    .iter()
                                    .find(|w| !is_window_visible_hwnd(w.hwnd))
                                    .map(|w| {
                                        (
                                            w.handle,
                                            w.workspace.clone(),
                                            w.hwnd,
                                            w.was_maximized.get(),
                                        )
                                    });
                                if let Some((handle, ws, hwnd, was_max)) = hidden {
                                    let _ =
                                        wake_managed_window(handle, ws, hwnd, was_max, None, cx);
                                } else if let Some((handle, hwnd, was_max)) = ev_windows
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
                                            windows: ev_windows.clone(),
                                            tray_guard: ev_tray.clone(),
                                            force_quit: ev_force_quit.clone(),
                                            keep_in_background: ev_keep_bg.clone(),
                                        },
                                        cx,
                                    );
                                }
                            }
                            AppEvent::Tray(TrayCommand::NewWindow) => {
                                let (hidden, visible_count) = {
                                    let list = ev_windows.borrow();
                                    let hidden = list
                                        .iter()
                                        .find(|w| !is_window_visible_hwnd(w.hwnd))
                                        .map(|w| {
                                            (
                                                w.handle,
                                                w.workspace.clone(),
                                                w.hwnd,
                                                w.was_maximized.get(),
                                            )
                                        });
                                    let vis = list
                                        .iter()
                                        .filter(|w| is_window_visible_hwnd(w.hwnd))
                                        .count();
                                    (hidden, vis)
                                };
                                if visible_count == 0
                                    && let Some((handle, ws, hwnd, was_max)) = hidden
                                {
                                    let _ =
                                        wake_managed_window(handle, ws, hwnd, was_max, None, cx);
                                } else {
                                    let loaded = AppSettings::load_with_diagnostics();
                                    let offset = (visible_count as f32).min(6.0) * 28.0;
                                    let geom = latest_window_geometry(&ev_windows, cx);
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
                                            windows: ev_windows.clone(),
                                            tray_guard: ev_tray.clone(),
                                            force_quit: ev_force_quit.clone(),
                                            keep_in_background: ev_keep_bg.clone(),
                                        },
                                        cx,
                                    );
                                }
                            }
                            AppEvent::ExternalIntent(intent) => {
                                if matches!(intent, LaunchIntent::StartBackground) {
                                    return;
                                }
                                let (hidden, visible_count) = {
                                    let list = ev_windows.borrow();
                                    let hidden = list
                                        .iter()
                                        .find(|w| !is_window_visible_hwnd(w.hwnd))
                                        .map(|w| {
                                            (
                                                w.handle,
                                                w.workspace.clone(),
                                                w.hwnd,
                                                w.was_maximized.get(),
                                            )
                                        });
                                    let vis = list
                                        .iter()
                                        .filter(|w| is_window_visible_hwnd(w.hwnd))
                                        .count();
                                    (hidden, vis)
                                };

                                // Fast path #1: wake an existing pre-warmed hidden window (~15 ms).
                                if let Some((handle, ws, hwnd, was_max)) = hidden
                                    && (visible_count == 0
                                        || matches!(intent, LaunchIntent::OpenNewWindow { .. }))
                                    && wake_managed_window(
                                        handle,
                                        ws,
                                        hwnd,
                                        was_max,
                                        Some(intent.clone()),
                                        cx,
                                    )
                                {
                                    return;
                                }

                                // Fast path #2: open an additional window inside this same warm
                                // GPUI process (~30 ms, sharing DX12 GPU & DirectWrite fonts).
                                if matches!(intent, LaunchIntent::OpenNewWindow { .. }) {
                                    let loaded = AppSettings::load_with_diagnostics();
                                    let offset = (visible_count as f32).min(6.0) * 28.0;
                                    let geom = latest_window_geometry(&ev_windows, cx);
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
                                            windows: ev_windows.clone(),
                                            tray_guard: ev_tray.clone(),
                                            force_quit: ev_force_quit.clone(),
                                            keep_in_background: ev_keep_bg.clone(),
                                        },
                                        cx,
                                    );
                                    return;
                                }

                                // Fast path #3: forward into the active visible window as a tab/navigation.
                                let target = ev_windows
                                    .borrow()
                                    .iter()
                                    .rev()
                                    .find(|w| is_window_visible_hwnd(w.hwnd))
                                    .map(|w| {
                                        (
                                            w.handle,
                                            w.workspace.clone(),
                                            w.hwnd,
                                            w.was_maximized.get(),
                                        )
                                    });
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
                                            windows: ev_windows.clone(),
                                            tray_guard: ev_tray.clone(),
                                            force_quit: ev_force_quit.clone(),
                                            keep_in_background: ev_keep_bg.clone(),
                                        },
                                        cx,
                                    );
                                }
                            }
                        }
                    });
                }
            })
            .detach();
        });
}
