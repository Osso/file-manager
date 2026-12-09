//! Workspace window creation, restoration and background visibility.

use crate::{theme, ui::workspace::Workspace};
use file_manager_core::{
    AppSession, ConfigLoadResult, DisplayArea, WindowBackdrop, WindowGeometry,
    resolve_window_restore,
};
use file_manager_platform::{
    LaunchIntent, TrayIconGuard, hide_window_hwnd, is_window_maximized_hwnd,
    is_window_visible_hwnd, show_and_focus_window_hwnd,
};
use gpui_kit::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Wayland app ID and desktop entry basename (`io.osso.file-manager.desktop`).
const APP_ID: &str = "io.osso.file-manager";

pub(crate) struct ManagedWindow {
    pub(crate) handle: AnyWindowHandle,
    pub(crate) workspace: Entity<Workspace>,
    pub(crate) hwnd: isize,
    pub(crate) was_maximized: Rc<Cell<bool>>,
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
    // Prefer the most recently opened visible window's live resized dimensions so opening a
    // second window immediately matches the current window size without requiring a restart.
    for w in list.iter().rev() {
        if is_window_visible_hwnd(w.hwnd)
            && let Some(geom) = w.workspace.read(cx).current_window_geometry()
        {
            return Some(geom);
        }
    }
    for w in list.iter().rev() {
        if let Some(geom) = w.workspace.read(cx).current_window_geometry() {
            return Some(geom);
        }
    }
    drop(list);
    AppSession::load().and_then(|s| s.window)
}

fn resolve_window_options(
    saved_geometry: Option<WindowGeometry>,
    backdrop: WindowBackdrop,
    start_hidden: bool,
    cascade_offset: f32,
    cx: &App,
) -> (WindowOptions, bool) {
    let (displays, display_areas) = collect_display_areas(cx);
    let mut saved_maximized = false;
    let (display_id, bounds) = saved_geometry
        .and_then(|saved| resolve_window_restore(saved, &display_areas))
        .map(|(idx, g)| {
            let area = &display_areas[idx];
            let max_x = area.visible_x + (area.visible_width - g.width).max(0.0);
            let max_y = area.visible_y + (area.visible_height - g.height).max(0.0);
            let x = (g.x + cascade_offset).clamp(area.visible_x, max_x);
            let y = (g.y + cascade_offset).clamp(area.visible_y, max_y);
            let rect = Bounds::new(point(px(x), px(y)), size(px(g.width), px(g.height)));
            saved_maximized = g.maximized && cascade_offset == 0.0;
            let wb = if saved_maximized {
                WindowBounds::Maximized(rect)
            } else {
                WindowBounds::Windowed(rect)
            };
            (Some(displays[idx].id()), wb)
        })
        .unwrap_or_else(|| {
            let mut b = WindowBounds::centered(None, size(px(1440.), px(900.)), cx);
            if cascade_offset > 0.0
                && let WindowBounds::Windowed(mut r) = b
            {
                r.origin.x += px(cascade_offset);
                r.origin.y += px(cascade_offset);
                b = WindowBounds::Windowed(r);
            }
            (None, b)
        });

    let options = WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        window_background: theme::gpui_window_background(backdrop),
        show: !start_hidden,
        focus: !start_hidden,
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
        window_decorations: cfg!(target_os = "linux").then_some(WindowDecorations::Client),
        app_owns_titlebar_drag: true,
        app_id: Some(APP_ID.to_string()),
        ..Default::default()
    };
    (options, saved_maximized)
}

pub(crate) struct WorkspaceWindowRequest {
    pub(crate) config_load: ConfigLoadResult,
    pub(crate) system_is_dark: bool,
    pub(crate) intent: LaunchIntent,
    pub(crate) session: Option<AppSession>,
    pub(crate) saved_geometry: Option<WindowGeometry>,
    pub(crate) start_hidden: bool,
    pub(crate) cascade_offset: f32,
}

pub(crate) struct WindowLifecycle {
    pub(crate) windows: Rc<RefCell<Vec<ManagedWindow>>>,
    pub(crate) tray_guard: Rc<RefCell<Option<TrayIconGuard>>>,
    pub(crate) force_quit: Arc<AtomicBool>,
    pub(crate) keep_in_background: Arc<AtomicBool>,
}

pub(crate) fn open_workspace_window(
    request: WorkspaceWindowRequest,
    lifecycle: WindowLifecycle,
    cx: &mut App,
) {
    let WorkspaceWindowRequest {
        config_load,
        system_is_dark,
        intent,
        session,
        saved_geometry,
        start_hidden,
        cascade_offset,
    } = request;
    let WindowLifecycle {
        windows,
        tray_guard,
        force_quit,
        keep_in_background,
    } = lifecycle;
    let initial_backdrop = config_load.settings.window_backdrop;
    let initial_rem = theme::effective_rem_size(&config_load.settings);
    let initial_palette = theme::resolve_palette_with_overrides(
        &config_load.settings,
        &config_load.effective_colors,
        config_load.theme_mode_override,
        system_is_dark,
    );
    let initial_is_dark = initial_palette.is_dark;
    let resolved_geom = saved_geometry.or_else(|| session.as_ref().and_then(|s| s.window));
    let (options, saved_maximized) = resolve_window_options(
        resolved_geom,
        initial_backdrop,
        start_hidden,
        cascade_offset,
        cx,
    );
    let was_maximized = Rc::new(Cell::new(saved_maximized));
    let hwnd_cell = Rc::new(Cell::new(0isize));
    let hwnd_capture = hwnd_cell.clone();

    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_rem_size(px(initial_rem));
        if let Ok(wh) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(win32) = wh.as_raw()
        {
            hwnd_capture.set(win32.hwnd.get());
        }
        theme::apply_backdrop_to_window(window, initial_backdrop, initial_is_dark);
        cx.new(|cx| {
            Workspace::new(
                config_load,
                system_is_dark,
                intent,
                session,
                start_hidden,
                window,
                cx,
            )
        })
    });

    // The window opens asynchronously; track it once it exists.
    cx.spawn(async move |cx| {
        let (handle, workspace) = match opening.await {
            Ok(opened) => opened,
            Err(err) => {
                eprintln!("Failed to open a workspace window: {err:#}");
                return;
            }
        };
        let hwnd = hwnd_cell.get();
        windows.borrow_mut().push(ManagedWindow {
            handle,
            workspace: workspace.clone(),
            hwnd,
            was_maximized: was_maximized.clone(),
        });
        cx.update(|cx| {
            register_window_close_handler(
                handle,
                workspace,
                hwnd,
                was_maximized,
                WindowLifecycle {
                    windows,
                    tray_guard,
                    force_quit,
                    keep_in_background,
                },
                cx,
            );
        });
    })
    .detach();
}

fn register_window_close_handler(
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
    hwnd: isize,
    was_maximized: Rc<Cell<bool>>,
    lifecycle: WindowLifecycle,
    cx: &mut App,
) {
    let WindowLifecycle {
        windows,
        tray_guard,
        force_quit,
        keep_in_background,
    } = lifecycle;
    let windows_for_close = windows.clone();
    let tray_for_close = tray_guard.clone();
    let ws_for_close = workspace.clone();
    let was_max_for_close = was_maximized.clone();
    let _ = handle.update(cx, move |_root, window, cx| {
        window.on_window_should_close(cx, move |window, cx| {
            if force_quit.load(Ordering::Acquire) {
                ws_for_close.update(cx, |ws, _| ws.save_session(Some(window)));
                windows_for_close
                    .borrow_mut()
                    .retain(|w| w.handle != handle);
                return true;
            }

            let visible_count = windows_for_close
                .borrow()
                .iter()
                .filter(|w| is_window_visible_hwnd(w.hwnd))
                .count();

            // Multi-window: closing any non-last window destroys just that window normally.
            if visible_count > 1 {
                ws_for_close.update(cx, |ws, _| ws.save_session(Some(window)));
                windows_for_close
                    .borrow_mut()
                    .retain(|w| w.handle != handle);
                return true;
            }

            // Instant Launch: hide the last window in the System Tray (0% CPU/GPU) instead of
            // destroying the DX12 GPU context so Win+E / relaunch opens in ~15 ms.
            if keep_in_background.load(Ordering::Acquire) {
                was_max_for_close.set(is_window_maximized_hwnd(hwnd));
                ws_for_close.update(cx, |ws, cx| {
                    ws.prepare_for_background_hide(window, cx);
                });
                hide_window_hwnd(hwnd);
                return false;
            }

            ws_for_close.update(cx, |ws, _| ws.save_session(Some(window)));
            windows_for_close
                .borrow_mut()
                .retain(|w| w.handle != handle);
            *tray_for_close.borrow_mut() = None;
            cx.quit();
            true
        });
    });
}

pub(crate) fn wake_managed_window(
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
    hwnd: isize,
    was_maximized: bool,
    intent: Option<LaunchIntent>,
    cx: &mut App,
) -> bool {
    handle
        .update(cx, move |_root, window, cx| {
            window.activate_window();
            show_and_focus_window_hwnd(hwnd, was_maximized);
            // Re-sync GPUI's cached mouse_position against the live Win32 cursor so no button
            // (such as Close `×`) remains visibly stuck in hover state from before SW_HIDE.
            window.bounds_changed(cx);
            workspace.update(cx, |ws, cx| {
                ws.on_revealed_from_background(intent, window, cx);
            });
        })
        .is_ok()
}
