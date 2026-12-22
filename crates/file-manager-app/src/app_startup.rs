//! Application startup, configuration watches, IPC and event dispatch.

use crate::ui::workspace::{AppCommand, AppCommandBus, mark_secondary_process, tokio_runtime};
use crate::{
    app_assets::FileManagerAssets,
    app_events::{AppEvent, AppEventContext, watch_config_folder},
    shortcuts, theme,
    window_management::{StartupWindows, open_startup_windows},
};
use file_manager_core::{AppSettings, ConfigLoadResult, read_file_stamp, remember_config_stamp};
use file_manager_platform::{
    DirectoryWatcher, LaunchIntent, ServerStart, SingleInstanceGuard, is_app_instance_running,
    parse_cli_args, start_single_instance_server, system_prefers_dark_mode,
    try_forward_to_running_instance,
};
use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt as _;
use gpui_kit::*;
use std::ops::ControlFlow;
use std::rc::Rc;
use std::time::Duration;
use tokio::signal::unix::{SignalKind, signal};

pub(crate) fn run() {
    let (launch_intent, force_new_window, standalone) = read_command_line();
    let initial_config = AppSettings::load_with_diagnostics();
    let effective_new_window = force_new_window || opens_another_window(standalone, &launch_intent);
    if forwarded_to_running_instance(standalone, &launch_intent, effective_new_window) {
        return;
    }

    let (app_ev_tx, app_ev_rx) = unbounded::<AppEvent>();
    let ControlFlow::Continue(single_instance_guard) =
        serve_single_instance(standalone, &launch_intent, force_new_window, &app_ev_tx)
    else {
        return;
    };
    // Only the process serving the socket owns session.json; another one (--standalone, or a
    // path the socket cannot carry) would replace its windows with its own.
    let owns_session = single_instance_guard.is_some();
    let plan = StartupWindows::for_launch(
        owns_session && initial_config.settings.restore_tabs_on_startup,
        effective_new_window,
    );
    if owns_session {
        quit_on_sigterm(app_ev_tx.clone());
    }
    let system_is_dark = system_prefers_dark_mode();
    gpui_kit::application()
        .with_assets(FileManagerAssets)
        .run(move |cx| {
            init_app(owns_session, cx);
            start_app(
                initial_config,
                system_is_dark,
                launch_intent,
                plan,
                &app_ev_tx,
                app_ev_rx,
                cx,
            );
        });
}

/// The app-wide event loop and the startup windows, once GPUI is running.
fn start_app(
    mut initial_config: ConfigLoadResult,
    system_is_dark: bool,
    launch_intent: LaunchIntent,
    plan: StartupWindows,
    app_ev_tx: &UnboundedSender<AppEvent>,
    app_ev_rx: UnboundedReceiver<AppEvent>,
    cx: &mut App,
) {
    let (events, watch_errors) = start_app_events(&initial_config, app_ev_tx);
    theme::refresh_desktop_accent();
    apply_initial_theme(&initial_config, system_is_dark, cx);
    shortcuts::install(&mut initial_config, events.windows.clone(), cx);
    install_command_bus(app_ev_tx, cx);
    open_startup_windows(
        initial_config,
        system_is_dark,
        launch_intent,
        plan,
        watch_errors,
        events.windows.clone(),
        cx,
    );
    spawn_app_event_loop(events, app_ev_rx, cx);
}

/// A plain launch while File Manager runs opens another window.
fn opens_another_window(standalone: bool, launch_intent: &LaunchIntent) -> bool {
    !standalone && matches!(launch_intent, LaunchIntent::OpenDefault) && is_app_instance_running()
}

/// Set up GPUI, fonts, key bindings and session ownership before opening windows.
fn init_app(owns_session: bool, cx: &mut App) {
    gpui_kit::init(cx);
    theme::register_bundled_fonts(cx);
    gpui_widgets::input::bind_keys(cx);
    if !owns_session {
        mark_secondary_process(cx);
    }
}

/// The theme of the config read at startup.
fn apply_initial_theme(config: &ConfigLoadResult, system_is_dark: bool, cx: &mut App) {
    let initial_palette = theme::resolve_palette_with_overrides(
        &config.settings,
        &config.effective_colors,
        config.theme_mode_override,
        system_is_dark,
    );
    theme::apply_theme(initial_palette, &config.settings, cx);
}

/// Process-wide event loop handling IPC launches, config reloads and multi-window creation
/// inside this single warm GPUI process.
fn spawn_app_event_loop(
    events: AppEventContext,
    mut app_ev_rx: UnboundedReceiver<AppEvent>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        while let Some(event) = app_ev_rx.next().await {
            cx.update(|cx| events.dispatch(event, cx));
        }
    })
    .detach();
}

/// SIGTERM (deploy.sh, or the desktop session ending) saves the session and quits once no
/// transfer is left, so it never cuts off a copy.
fn quit_on_sigterm(app_ev_tx: UnboundedSender<AppEvent>) {
    tokio_runtime().spawn(async move {
        let mut sigterm = match signal(SignalKind::terminate()) {
            Ok(sigterm) => sigterm,
            Err(err) => {
                eprintln!("file-manager: SIGTERM will not wait for transfers: {err}");
                return;
            }
        };
        sigterm.recv().await;
        let quit = || AppEvent::Command(AppCommand::TryForceQuit);
        while app_ev_tx.unbounded_send(quit()).is_ok() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
}

/// A bad command line prints the usage and exits with status 2.
fn read_command_line() -> (LaunchIntent, bool, bool) {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    parse_cli_args(&args).unwrap_or_else(|err| {
        eprintln!(
            "file-manager: {err}\nUsage: file-manager [--new-window] [--select] [--standalone] [PATH]\n       \
             file-manager --file-picker|--save-picker [--multiple] [--directory] \
             [--title T] [--initial-name N] [--output-file F] \
             [--filters FILTERS] [--current-filter FILTER] [PATH]"
        );
        std::process::exit(2);
    })
}

/// Whether the launch went to an already-running File Manager over its Unix socket. A launch
/// always tries this — even for new windows — so it reuses that process's warm GPU context.
/// Never when `standalone`; debug (`cargo run`) uses its own dev socket so it never wakes an
/// installed release build.
fn forwarded_to_running_instance(
    standalone: bool,
    intent: &LaunchIntent,
    new_window: bool,
) -> bool {
    !standalone && try_forward_to_running_instance(&intent_for(intent, new_window))
}

/// `intent`, to open in a window of its own when `new_window`.
fn intent_for(intent: &LaunchIntent, new_window: bool) -> LaunchIntent {
    if new_window {
        intent.clone().into_new_window()
    } else {
        intent.clone()
    }
}

/// Serves the single-instance socket, unless `standalone`, so later launches reach this
/// process through `app_ev_tx`. `Break` when another File Manager took the socket in the
/// meantime and got this launch, like the forward before, with a plain launch as another
/// window.
fn serve_single_instance(
    standalone: bool,
    launch_intent: &LaunchIntent,
    force_new_window: bool,
    app_ev_tx: &UnboundedSender<AppEvent>,
) -> ControlFlow<(), Option<SingleInstanceGuard>> {
    if standalone {
        return ControlFlow::Continue(None);
    }
    let ipc_ev_tx = app_ev_tx.clone();
    let server = start_single_instance_server(move |intent| {
        let _ = ipc_ev_tx.unbounded_send(AppEvent::ExternalIntent(intent));
    });
    match server {
        ServerStart::Serving(guard) => ControlFlow::Continue(Some(guard)),
        ServerStart::Unavailable => ControlFlow::Continue(None),
        ServerStart::OtherInstance => {
            let new_window = force_new_window || matches!(launch_intent, LaunchIntent::OpenDefault);
            if try_forward_to_running_instance(&intent_for(launch_intent, new_window)) {
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(None)
        }
    }
}

/// The app's event context, with the config and theme folders watched, and why live reload
/// is off for any of them.
fn start_app_events(
    initial_config: &ConfigLoadResult,
    app_ev_tx: &UnboundedSender<AppEvent>,
) -> (AppEventContext, Vec<String>) {
    let ConfigWatchState {
        mut guards,
        themes_dir_watched,
        mut errors,
    } = start_config_watchers(app_ev_tx);
    remember_config_stamp(initial_config.stamp);
    if let Some(watcher) = watch_noctalia(app_ev_tx) {
        match watcher {
            Ok(watcher) => guards.push(watcher),
            Err(error) => errors.push(format!("Noctalia edits will not reload: {error}")),
        }
    }
    let events = AppEventContext {
        windows: Rc::default(),
        tx: app_ev_tx.clone(),
        extra_theme_watcher: Rc::default(),
        last_theme_stamp: Rc::default(),
        themes_dir_watched,
        _config_watchers: guards,
    };
    errors.extend(events.update_external_theme_watch(initial_config));
    // After the watchers start, so an edit in between is not missed.
    *events.last_theme_stamp.borrow_mut() = initial_config
        .resolved_theme_path
        .as_ref()
        .map(|p| (p.clone(), read_file_stamp(p)));
    (events, errors)
}

/// Watch the directory so atomic replacements of colors.json are visible too.
fn watch_noctalia(tx: &UnboundedSender<AppEvent>) -> Option<Result<DirectoryWatcher, String>> {
    let path = pi_theme::noctalia::colors_path()?;
    let dir = path.parent()?.to_owned();
    let tx = tx.clone();
    dir.is_dir().then(|| {
        DirectoryWatcher::start(dir, move |_| {
            if let Err(error) = tx.unbounded_send(AppEvent::DesktopAccentChanged) {
                eprintln!("file-manager: sending desktop accent change: {error}");
            }
        })
    })
}

struct ConfigWatchState {
    guards: Vec<DirectoryWatcher>,
    themes_dir_watched: bool,
    /// Why live reload is off for a folder, shown when the first window opens.
    errors: Vec<String>,
}

/// Live-reload watchers on `<config_dir>` and `<config_dir>/themes`, so editing `config.toml`
/// or a theme updates every open window live. A theme kept elsewhere is watched by
/// `AppEventContext::update_external_theme_watch`.
fn start_config_watchers(app_ev_tx: &UnboundedSender<AppEvent>) -> ConfigWatchState {
    let mut guards = Vec::new();
    let mut errors = Vec::new();
    let config_dir = AppSettings::config_dir();
    if let Err(err) = std::fs::create_dir_all(&config_dir) {
        errors.push(format!("Failed to create {}: {err}", config_dir.display()));
    }
    match watch_config_folder(config_dir, app_ev_tx) {
        Ok(w) => guards.push(w),
        Err(err) => errors.push(format!("config.toml edits will not reload: {err}")),
    }
    let themes_dir = AppSettings::themes_dir();
    let mut themes_dir_watched = false;
    if themes_dir.is_dir() {
        match watch_config_folder(themes_dir, app_ev_tx) {
            Ok(w) => {
                guards.push(w);
                themes_dir_watched = true;
            }
            Err(err) => errors.push(format!("Theme edits will not reload: {err}")),
        }
    }
    ConfigWatchState {
        guards,
        themes_dir_watched,
        errors,
    }
}

fn install_command_bus(app_ev_tx: &UnboundedSender<AppEvent>, cx: &mut App) {
    let (cmd_tx, mut cmd_rx) = unbounded::<AppCommand>();
    cx.set_global(AppCommandBus { tx: cmd_tx });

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
}

#[cfg(test)]
mod tests {
    use crate::window_management::StartupWindows;

    fn plan(restore_windows: bool, new_window: bool) -> (bool, bool) {
        let plan = StartupWindows::for_launch(restore_windows, new_window);
        (plan.restore(), plan.extra_window())
    }

    #[test]
    fn a_cold_new_window_restores_the_saved_windows_and_opens_its_own() {
        assert_eq!(plan(true, true), (true, true));
    }

    #[test]
    fn a_plain_cold_start_restores_without_an_extra_window() {
        assert_eq!(plan(true, false), (true, false));
    }

    #[test]
    fn without_restore_there_is_no_extra_window() {
        assert_eq!(plan(false, true), (false, false));
        assert_eq!(plan(false, false), (false, false));
    }
}
