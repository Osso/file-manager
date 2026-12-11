//! Workspace window creation, restoration and background visibility.

use crate::ui::workspace::{
    QuitScope, begin_window_restore, end_window_restore, forget_window_session, owns_session_file,
};
use crate::{theme, ui::workspace::Workspace};
use file_manager_core::{
    AppSession, ConfigLoadResult, DisplayArea, SavedWindow, WindowGeometry, resolve_window_restore,
};
use file_manager_platform::LaunchIntent;
use gpui_kit::*;
use std::{cell::RefCell, rc::Rc};

/// Wayland app ID and desktop entry basename (`io.osso.file-manager.desktop`).
const APP_ID: &str = "io.osso.file-manager";

pub(crate) struct ManagedWindow {
    pub(crate) handle: AnyWindowHandle,
    pub(crate) workspace: Entity<Workspace>,
}

fn collect_display_areas(cx: &App) -> (Vec<Rc<dyn PlatformDisplay>>, Vec<DisplayArea>) {
    let displays = cx.displays();
    let primary_id = cx.primary_display().map(|d| d.id());
    let display_areas = displays
        .iter()
        .map(|d| {
            let b = d.bounds();
            let vb = d.visible_bounds();
            DisplayArea {
                uuid: d.uuid().ok(),
                is_primary: Some(d.id()) == primary_id,
                x: f32::from(b.origin.x),
                y: f32::from(b.origin.y),
                width: f32::from(b.size.width),
                height: f32::from(b.size.height),
                visible_x: f32::from(vb.origin.x),
                visible_y: f32::from(vb.origin.y),
                visible_width: f32::from(vb.size.width),
                visible_height: f32::from(vb.size.height),
            }
        })
        .collect();
    (displays, display_areas)
}

pub(crate) fn latest_window_geometry(
    windows: &RefCell<Vec<ManagedWindow>>,
    cx: &App,
) -> Option<WindowGeometry> {
    let list = windows.borrow();
    // Prefer the most recently opened window's live resized dimensions so opening a second
    // window immediately matches the current window size without requiring a restart.
    for w in list.iter().rev() {
        if let Some(geom) = w.workspace.read(cx).current_window_geometry() {
            return Some(geom);
        }
    }
    drop(list);
    if !owns_session_file(cx) {
        return None;
    }
    // A load error was shown when the app started; this only picks a window size.
    match AppSession::load() {
        Ok(session) => session.and_then(|s| s.windows.last().and_then(|w| w.window)),
        Err(err) => {
            eprintln!("file-manager: {err}");
            None
        }
    }
}

fn resolve_window_options(
    saved_geometry: Option<WindowGeometry>,
    cascade_offset: f32,
    cx: &App,
) -> WindowOptions {
    let (displays, display_areas) = collect_display_areas(cx);
    let (display_id, bounds) = saved_geometry
        .and_then(|saved| resolve_window_restore(saved, &display_areas))
        .map(|(idx, g)| {
            let bounds = restored_bounds(g, &display_areas[idx], cascade_offset);
            (Some(displays[idx].id()), bounds)
        })
        .unwrap_or_else(|| (None, default_bounds(cascade_offset, cx)));

    WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        titlebar: Some(TitlebarOptions {
            title: Some(
                if cfg!(debug_assertions) {
                    "File Manager (Dev)"
                } else {
                    "File Manager"
                }
                .into(),
            ),
            appears_transparent: true,
            traffic_light_position: Some(point(px(9.), px(9.))),
        }),
        window_decorations: Some(WindowDecorations::Client),
        app_owns_titlebar_drag: true,
        app_id: Some(APP_ID.to_string()),
        ..Default::default()
    }
}

/// Saved window geometry `g` on `area`, moved down-right by `cascade_offset` and kept inside
/// the visible area; maximized only when not cascaded.
fn restored_bounds(g: WindowGeometry, area: &DisplayArea, cascade_offset: f32) -> WindowBounds {
    let max_x = area.visible_x + (area.visible_width - g.width).max(0.0);
    let max_y = area.visible_y + (area.visible_height - g.height).max(0.0);
    let x = (g.x + cascade_offset).clamp(area.visible_x, max_x);
    let y = (g.y + cascade_offset).clamp(area.visible_y, max_y);
    let rect = Bounds::new(point(px(x), px(y)), size(px(g.width), px(g.height)));
    if g.maximized && cascade_offset == 0.0 {
        WindowBounds::Maximized(rect)
    } else {
        WindowBounds::Windowed(rect)
    }
}

/// A centered 1440×900 window, moved down-right by `cascade_offset`.
fn default_bounds(cascade_offset: f32, cx: &App) -> WindowBounds {
    let bounds = WindowBounds::centered(None, size(px(1440.), px(900.)), cx);
    match bounds {
        WindowBounds::Windowed(mut r) if cascade_offset > 0.0 => {
            r.origin.x += px(cascade_offset);
            r.origin.y += px(cascade_offset);
            WindowBounds::Windowed(r)
        }
        other => other,
    }
}

pub(crate) struct WorkspaceWindowRequest {
    pub(crate) config_load: ConfigLoadResult,
    pub(crate) system_is_dark: bool,
    pub(crate) intent: LaunchIntent,
    pub(crate) session: Option<SavedWindow>,
    pub(crate) saved_geometry: Option<WindowGeometry>,
    pub(crate) cascade_offset: f32,
    /// Shown in the window as an error once it is open (why the saved tabs were not restored).
    pub(crate) startup_error: Option<String>,
}

/// A window that did not open is reported on stderr (there is no window for a toast); one
/// being restored from the session also ends its part of the restore.
fn report_window_open_failure(err: impl std::fmt::Display, restoring: bool, cx: &mut AsyncApp) {
    eprintln!("file-manager: failed to open a workspace window: {err:#}");
    if restoring && let Err(err) = cx.update(end_window_restore) {
        eprintln!("file-manager: {err}");
    }
}

pub(crate) fn open_workspace_window(
    request: WorkspaceWindowRequest,
    windows: Rc<RefCell<Vec<ManagedWindow>>>,
    cx: &mut App,
) {
    let WorkspaceWindowRequest {
        config_load,
        system_is_dark,
        intent,
        session,
        saved_geometry,
        cascade_offset,
        startup_error,
    } = request;
    let initial_rem = theme::effective_rem_size(&config_load.settings);
    let resolved_geom = saved_geometry.or_else(|| session.as_ref().and_then(|s| s.window));
    let restoring = session.is_some();
    let options = resolve_window_options(resolved_geom, cascade_offset, cx);

    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_rem_size(px(initial_rem));
        cx.new(|cx| Workspace::new(config_load, system_is_dark, intent, session, window, cx))
    });

    // The window opens asynchronously; track it once it exists.
    cx.spawn(async move |cx| match opening.await {
        Ok(opened) => track_opened_window(opened, startup_error, windows, cx),
        Err(err) => report_window_open_failure(err, restoring, cx),
    })
    .detach();
}

/// Adds a window that opened to `windows`, showing `startup_error` in it.
fn track_opened_window(
    (handle, workspace): (AnyWindowHandle, Entity<Workspace>),
    startup_error: Option<String>,
    windows: Rc<RefCell<Vec<ManagedWindow>>>,
    cx: &mut AsyncApp,
) {
    if let Some(err) = startup_error {
        cx.update(|cx| {
            workspace.update(cx, |ws, cx| ws.show_error_toast(err, cx));
        });
    }
    windows.borrow_mut().push(ManagedWindow {
        handle,
        workspace: workspace.clone(),
    });
    cx.update(|cx| register_window_close_handler(handle, workspace, windows, cx));
}

/// Opens the startup windows: with `restore`, one per saved window, the first also showing
/// `intent`; otherwise one window with `intent` at the last saved bounds.
pub(crate) fn open_startup_windows(
    config_load: ConfigLoadResult,
    system_is_dark: bool,
    intent: LaunchIntent,
    restore: bool,
    mut startup_errors: Vec<String>,
    windows: Rc<RefCell<Vec<ManagedWindow>>>,
    cx: &mut App,
) {
    let saved = load_saved_windows(&mut startup_errors, cx);
    let startup_error = (!startup_errors.is_empty()).then(|| startup_errors.join("\n"));
    let saved_geometry = saved.first().and_then(|w| w.window);
    if restore {
        begin_window_restore(saved.len(), cx);
    }
    let mut restored = saved.into_iter().filter(|_| restore);
    open_workspace_window(
        WorkspaceWindowRequest {
            config_load: config_load.clone(),
            system_is_dark,
            intent,
            session: restored.next(),
            startup_error,
            saved_geometry,
            cascade_offset: 0.0,
        },
        windows.clone(),
        cx,
    );
    for session in restored {
        open_workspace_window(
            WorkspaceWindowRequest {
                config_load: config_load.clone(),
                system_is_dark,
                intent: LaunchIntent::OpenDefault,
                session: Some(session),
                startup_error: None,
                saved_geometry: None,
                cascade_offset: 0.0,
            },
            windows.clone(),
            cx,
        );
    }
}

/// The windows saved by the last session; none when it cannot be read, with the reason added
/// to `errors`, or when another process owns it.
fn load_saved_windows(errors: &mut Vec<String>, cx: &App) -> Vec<SavedWindow> {
    if !owns_session_file(cx) {
        return Vec::new();
    }
    match AppSession::load() {
        Ok(session) => session.map(|s| s.windows).unwrap_or_default(),
        Err(err) => {
            errors.push(err);
            Vec::new()
        }
    }
}

fn register_window_close_handler(
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
    windows: Rc<RefCell<Vec<ManagedWindow>>>,
    cx: &mut App,
) {
    let registered = handle.update(cx, move |_root, window, cx| {
        window.on_window_should_close(cx, move |window, cx| {
            close_window_or_ask(handle, &workspace, &windows, window, cx)
        });
    });
    if let Err(err) = registered {
        eprintln!("file-manager: a window closed before its close handler was set: {err}");
    }
}

/// Closes window `handle` as its close button does (see [`close_window_or_ask`]).
pub(crate) fn close_window(
    handle: AnyWindowHandle,
    windows: &Rc<RefCell<Vec<ManagedWindow>>>,
    cx: &mut App,
) {
    let Some(workspace) = windows
        .borrow()
        .iter()
        .find(|w| w.handle == handle)
        .map(|w| w.workspace.clone())
    else {
        return;
    };
    let closed = handle.update(cx, |_root, window, cx| {
        if close_window_or_ask(handle, &workspace, windows, window, cx) {
            window.remove_window();
        }
    });
    if let Err(err) = closed {
        eprintln!("file-manager: a window closed before it could be closed: {err}");
    }
}

/// A window's close: vetoed while its own transfers run (the question replaces it), then
/// the usual end — the last window out saves the session and quits the application.
fn close_window_or_ask(
    handle: AnyWindowHandle,
    workspace: &Entity<Workspace>,
    windows: &Rc<RefCell<Vec<ManagedWindow>>>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    // Closing a picker chooses nothing: the caller must see a cancel.
    if workspace.read(cx).file_picker.is_some() {
        workspace.read(cx).cancel_file_picker();
    }
    if veto_close_for_transfers(workspace, cx) {
        return false;
    }
    finish_window_close(handle, workspace, windows, window, cx);
    true
}

/// While this window's transfers run, asks instead of closing (`true` = veto the close);
/// a window already waiting to close after cancelling is let through when they stop.
fn veto_close_for_transfers(workspace: &Entity<Workspace>, cx: &mut App) -> bool {
    workspace.update(cx, |ws, cx| {
        if ws.running_transfer_count() == 0 {
            return false;
        }
        if !ws.shows_quit_transfers_prompt() && !ws.quit_is_pending() {
            ws.open_quit_transfers_prompt(ws.running_transfer_count(), QuitScope::Window, cx);
        }
        true
    })
}

/// The second half of a window close: drop it from the list; the last window quits.
fn finish_window_close(
    handle: AnyWindowHandle,
    workspace: &Entity<Workspace>,
    windows: &Rc<RefCell<Vec<ManagedWindow>>>,
    window: &mut Window,
    cx: &mut App,
) {
    windows.borrow_mut().retain(|w| w.handle != handle);
    if windows.borrow().is_empty() {
        workspace.update(cx, |ws, cx| ws.save_session_at_quit(window, cx));
        cx.quit();
    } else {
        forget_window_session(handle.window_id(), cx);
    }
}
