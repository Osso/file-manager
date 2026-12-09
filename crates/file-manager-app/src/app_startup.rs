//! Application startup, configuration watches, IPC and event dispatch.

use crate::ui::workspace::{
    AcceptAddressSuggestion, AppCommand, AppCommandBus, CancelOrDismiss, CloseTab, CompleteAddress,
    CopySelected, CreateNewFolder, CutSelected, DeletePermanent, DeleteToTrash, FocusAddressBar,
    GoBack, GoForward, GoUp, NewTab, NextTab, OpenBulkRename, OpenCommandPalette, OpenFavorites,
    OpenGlobalSearch, OpenSettings, PasteItems, PrevTab, Quit, RedoActionCmd, RefreshPane,
    RenameSelected, SelectAllItems, SwitchActivePane, ToggleHiddenFiles, ToggleInspector,
    ToggleSidebar, ToggleSplitPane, UndoActionCmd,
};
use crate::{
    app_assets::FileManagerAssets,
    app_events::{
        AppEvent, AppEventContext, ConfigFileStamps, read_file_stamp, spawn_tray_if_needed,
    },
    cli_args::{extract_shell_folder_open_arg, take_standalone_arg},
    theme,
    window_management::{
        ManagedWindow, WindowLifecycle, WorkspaceWindowRequest, open_workspace_window,
    },
};
use file_manager_core::{AppSession, AppSettings, ConfigLoadResult, is_recent_self_save};
use file_manager_platform::{
    DefaultExplorerStatus, DirectoryWatcher, LaunchIntent, TrayIconGuard,
    delegate_to_windows_explorer, enable_default_explorer, ensure_win_e_daemon_running,
    is_app_instance_running, parse_cli_args, query_default_explorer_status,
    restore_windows_explorer, run_win_e_daemon, start_single_instance_server, stop_win_e_daemon,
    system_prefers_dark_mode, try_forward_to_running_instance,
    try_navigate_foreground_windows_explorer,
};
use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::StreamExt as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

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

    if execute_platform_launch_intent(&launch_intent) {
        return;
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

    spawn_win_e_daemon_if_needed(&initial_settings, is_dev_or_standalone);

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
            theme::register_bundled_fonts(cx);
            let initial_palette = theme::resolve_palette_with_overrides(
                &initial_config.settings,
                &initial_config.effective_colors,
                initial_config.theme_mode_override,
                system_is_dark,
            );
            theme::apply_theme(initial_palette, &initial_config.settings, cx);

            let ConfigWatchState {
                guards: _config_watchers_guard,
                extra_theme_watcher,
                last_config_stamps,
                themes_dir_watched,
            } = start_config_watchers(&initial_config, &app_ev_tx);

            let (force_quit, keep_in_background) =
                install_command_bus(&initial_settings, is_dev_or_standalone, &app_ev_tx, cx);

            register_workspace_key_bindings(cx);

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
            let events = AppEventContext {
                windows: windows.clone(),
                tray: tray_guard.clone(),
                tx: app_ev_tx.clone(),
                force_quit: force_quit.clone(),
                keep_bg: keep_in_background.clone(),
                extra_theme_watcher: extra_theme_watcher.clone(),
                last_config_stamps: last_config_stamps.clone(),
                themes_dir_watched,
            };
            cx.spawn(async move |cx| {
                while let Some(event) = app_ev_rx.next().await {
                    cx.update(|cx| events.dispatch(event, cx));
                }
            })
            .detach();
        });
}

fn register_workspace_key_bindings(cx: &mut App) {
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
        // Registered after the input defaults, so it wins over their Tab (IndentInline).
        KeyBinding::new("tab", CompleteAddress, Some("AddressBar > Input")),
        KeyBinding::new("right", AcceptAddressSuggestion, Some("AddressBar > Input")),
        KeyBinding::new("end", AcceptAddressSuggestion, Some("AddressBar > Input")),
        KeyBinding::new("alt-d", FocusAddressBar, Some("FileManagerWorkspace")),
        KeyBinding::new("alt-left", GoBack, Some("FileManagerWorkspace")),
        KeyBinding::new("alt-right", GoForward, Some("FileManagerWorkspace")),
        KeyBinding::new("alt-up", GoUp, Some("FileManagerWorkspace")),
        KeyBinding::new("f5", RefreshPane, Some("FileManagerWorkspace")),
        KeyBinding::new("ctrl-r", RefreshPane, Some("FileManagerWorkspace")),
        KeyBinding::new("ctrl-f", OpenFavorites, Some("FileManagerWorkspace")),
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
}

fn execute_platform_launch_intent(launch_intent: &LaunchIntent) -> bool {
    match launch_intent {
        LaunchIntent::RunWinEDaemon => {
            if let Err(err) = run_win_e_daemon() {
                eprintln!("Win+E daemon failed: {err}");
                std::process::exit(1);
            }
            return true;
        }
        LaunchIntent::StopWinEDaemon => {
            stop_win_e_daemon();
            return true;
        }
        LaunchIntent::RestoreDefaultExplorer => {
            if let Err(err) = restore_windows_explorer() {
                eprintln!("Failed to restore Windows Explorer: {err}");
                std::process::exit(1);
            }
            let mut settings = AppSettings::load();
            settings.replace_default_explorer = false;
            let _ = settings.save();
            return true;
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
            return true;
        }
        LaunchIntent::DelegateToWindowsExplorer(target) => {
            let _ = delegate_to_windows_explorer(target);
            return true;
        }
        LaunchIntent::StartBackground => {
            // Never launch a duplicate pre-warmed background instance.
            if is_app_instance_running() {
                return true;
            }
        }
        _ => {}
    }

    false
}

const CONFIG_SELF_SAVE_WINDOW_MS: u64 = 700;

struct ConfigWatchState {
    guards: Vec<DirectoryWatcher>,
    extra_theme_watcher: Rc<RefCell<Option<(std::path::PathBuf, DirectoryWatcher)>>>,
    last_config_stamps: Rc<RefCell<ConfigFileStamps>>,
    themes_dir_watched: bool,
}

fn start_config_watchers(
    initial_config: &ConfigLoadResult,
    app_ev_tx: &UnboundedSender<AppEvent>,
) -> ConfigWatchState {
    // Live-reload watcher on `<config_dir>` (and optional external `theme_file` dir)
    // so editing `config.toml` or running pywal/matugen updates every open window live.
    let mut config_watchers: Vec<DirectoryWatcher> = Vec::new();
    let config_dir = AppSettings::config_dir();
    let _ = std::fs::create_dir_all(&config_dir);
    let cfg_tx = app_ev_tx.clone();
    if let Ok(w) = DirectoryWatcher::start(config_dir.clone(), move |_| {
        if !is_recent_self_save(CONFIG_SELF_SAVE_WINDOW_MS) {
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
    ConfigWatchState {
        guards: config_watchers,
        extra_theme_watcher,
        last_config_stamps,
        themes_dir_watched,
    }
}

fn spawn_win_e_daemon_if_needed(initial_settings: &AppSettings, is_dev_or_standalone: bool) {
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
}

fn install_command_bus(
    initial_settings: &AppSettings,
    is_dev_or_standalone: bool,
    app_ev_tx: &UnboundedSender<AppEvent>,
    cx: &mut App,
) -> (Arc<AtomicBool>, Arc<AtomicBool>) {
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
    (force_quit, keep_in_background)
}
