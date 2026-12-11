//! Application startup, configuration watches, IPC and event dispatch.

use crate::ui::workspace::{
    AcceptAddressSuggestion, AppCommand, AppCommandBus, CancelOrDismiss, CloseTab, CompleteAddress,
    CopySelected, CreateNewFolder, CutSelected, DeletePermanent, DeleteToTrash, FocusAddressBar,
    FocusTransfers, GoBack, GoForward, GoUp, NewTab, NextPickerFilter, NextTab, OpenBulkRename,
    OpenCommandPalette, OpenFavorites, OpenGlobalSearch, OpenSettings, OpenWithSelected,
    PasteItems, PrevPickerFilter, PrevTab, Quit, RedoActionCmd, RefreshPane, RenameSelected,
    SelectAllItems, SelectTabNumber, ToggleHiddenFiles, ToggleSearchScope, ToggleSidebar,
    UndoActionCmd, mark_secondary_process,
};
use crate::{
    app_assets::FileManagerAssets,
    app_events::{AppEvent, AppEventContext, watch_config_folder},
    cli_args::take_standalone_arg,
    theme,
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
    let system_is_dark = system_prefers_dark_mode();
    gpui_kit::application()
        .with_assets(FileManagerAssets)
        .run(move |cx| {
            init_app(&initial_config, system_is_dark, owns_session, cx);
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
    initial_config: ConfigLoadResult,
    system_is_dark: bool,
    launch_intent: LaunchIntent,
    plan: StartupWindows,
    app_ev_tx: &UnboundedSender<AppEvent>,
    app_ev_rx: UnboundedReceiver<AppEvent>,
    cx: &mut App,
) {
    let (events, watch_errors) = start_app_events(&initial_config, app_ev_tx);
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

/// The launch the command line asks for, whether `--new-window` was given, and whether this
/// process runs on its own (`--standalone`, or a File Picker: an isolated dialog process, so
/// portal/CLI callers block until the user selects path(s) or cancels, without touching
/// session state).
fn read_command_line() -> (LaunchIntent, bool, bool) {
    let mut raw_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let standalone = take_standalone_arg(&mut raw_args);
    let (launch_intent, force_new_window) = parse_launch_args(&raw_args);
    let standalone = standalone || matches!(launch_intent, LaunchIntent::FilePicker(_));
    (launch_intent, force_new_window, standalone)
}

/// A plain launch while File Manager runs opens another window.
fn opens_another_window(standalone: bool, launch_intent: &LaunchIntent) -> bool {
    !standalone && matches!(launch_intent, LaunchIntent::OpenDefault) && is_app_instance_running()
}

/// The app-wide setup before any window: GPUI, fonts, the startup theme, the key bindings,
/// and whether this process owns the session file.
fn init_app(config: &ConfigLoadResult, system_is_dark: bool, owns_session: bool, cx: &mut App) {
    gpui_kit::init(cx);
    theme::register_bundled_fonts(cx);
    apply_initial_theme(config, system_is_dark, cx);
    register_workspace_key_bindings(cx);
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

/// The launch the command line asks for and whether `--new-window` was given; a bad command
/// line prints the usage and exits with status 2.
fn parse_launch_args(raw_args: &[std::ffi::OsString]) -> (LaunchIntent, bool) {
    parse_cli_args(raw_args).unwrap_or_else(|err| {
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

const WORKSPACE: Option<&str> = Some("FileManagerWorkspace");

/// The app's key bindings. Later bindings win over earlier ones for the same keys, so the
/// groups bind in this order.
fn register_workspace_key_bindings(cx: &mut App) {
    cx.bind_keys(tab_and_address_bar_keys());
    cx.bind_keys(navigation_and_panel_keys());
    cx.bind_keys(file_and_app_keys());
    const TAB_KEYS: [&str; 9] = [
        "ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8", "ctrl-9",
    ];
    cx.bind_keys(
        TAB_KEYS
            .into_iter()
            .zip(1..)
            .map(|(keys, n)| KeyBinding::new(keys, SelectTabNumber(n), WORKSPACE)),
    );
}

/// Tabs, the address bar, and Tab in inputs and QuickLook.
fn tab_and_address_bar_keys() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("ctrl-t", NewTab, WORKSPACE),
        // In a picker with 2+ filters, Ctrl+T cycles the filter instead of opening a tab;
        // the binding is registered after Ctrl+T, so it wins there when it fires.
        KeyBinding::new("ctrl-t", NextPickerFilter, WORKSPACE),
        KeyBinding::new("ctrl-shift-t", PrevPickerFilter, WORKSPACE),
        KeyBinding::new("ctrl-w", CloseTab, WORKSPACE),
        KeyBinding::new("ctrl-tab", NextTab, WORKSPACE),
        KeyBinding::new("ctrl-shift-tab", PrevTab, WORKSPACE),
        KeyBinding::new("ctrl-l", FocusAddressBar, WORKSPACE),
        // Registered after the input defaults, so it wins over their Tab (IndentInline).
        KeyBinding::new("tab", CompleteAddress, Some("AddressBar > Input")),
        KeyBinding::new("tab", ToggleSearchScope, Some("GlobalSearch")),
        // QuickLook has no tab stops: Tab must not move focus to the list behind it, where
        // its keys stop working.
        KeyBinding::new("tab", NoAction, Some("QuickLook")),
        KeyBinding::new("shift-tab", NoAction, Some("QuickLook")),
        KeyBinding::new("right", AcceptAddressSuggestion, Some("AddressBar > Input")),
        KeyBinding::new("end", AcceptAddressSuggestion, Some("AddressBar > Input")),
    ]
}

/// History, refresh, and the panels and modals.
fn navigation_and_panel_keys() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("alt-d", FocusAddressBar, WORKSPACE),
        KeyBinding::new("alt-left", GoBack, WORKSPACE),
        KeyBinding::new("alt-right", GoForward, WORKSPACE),
        KeyBinding::new("alt-up", GoUp, WORKSPACE),
        KeyBinding::new("f5", RefreshPane, WORKSPACE),
        KeyBinding::new("ctrl-r", RefreshPane, WORKSPACE),
        KeyBinding::new("ctrl-f", OpenFavorites, WORKSPACE),
        KeyBinding::new("ctrl-j", FocusTransfers, WORKSPACE),
        KeyBinding::new("ctrl-k", OpenGlobalSearch, WORKSPACE),
        KeyBinding::new("ctrl-shift-p", OpenCommandPalette, WORKSPACE),
        KeyBinding::new("ctrl-shift-r", OpenBulkRename, WORKSPACE),
        KeyBinding::new("ctrl-b", ToggleSidebar, WORKSPACE),
        KeyBinding::new("ctrl-h", ToggleHiddenFiles, WORKSPACE),
    ]
}

/// Selection, clipboard, undo, file operations, settings and quit.
fn file_and_app_keys() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("ctrl-a", SelectAllItems, WORKSPACE),
        KeyBinding::new("ctrl-c", CopySelected, WORKSPACE),
        KeyBinding::new("ctrl-x", CutSelected, WORKSPACE),
        KeyBinding::new("ctrl-v", PasteItems, WORKSPACE),
        KeyBinding::new("ctrl-z", UndoActionCmd, WORKSPACE),
        KeyBinding::new("ctrl-y", RedoActionCmd, WORKSPACE),
        KeyBinding::new("ctrl-shift-z", RedoActionCmd, WORKSPACE),
        KeyBinding::new("ctrl-shift-n", CreateNewFolder, WORKSPACE),
        KeyBinding::new("f2", RenameSelected, WORKSPACE),
        KeyBinding::new("alt-enter", OpenWithSelected, WORKSPACE),
        KeyBinding::new("delete", DeleteToTrash, WORKSPACE),
        KeyBinding::new("shift-delete", DeletePermanent, WORKSPACE),
        KeyBinding::new("ctrl-,", OpenSettings, WORKSPACE),
        KeyBinding::new("escape", CancelOrDismiss, WORKSPACE),
        KeyBinding::new("ctrl-q", Quit, WORKSPACE),
    ]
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
        guards,
        themes_dir_watched,
        mut errors,
    } = start_config_watchers(app_ev_tx);
    remember_config_stamp(initial_config.stamp);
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
