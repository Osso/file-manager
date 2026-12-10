//! Window geometry and session persistence.

use super::*;

impl Workspace {
    pub(super) fn capture_window_geometry(&mut self, window: &Window, cx: Option<&Context<Self>>) {
        let (rect, maximized) = match window.window_bounds() {
            WindowBounds::Windowed(r) => (r, false),
            WindowBounds::Maximized(r) | WindowBounds::Fullscreen(r) => (r, true),
        };
        let display_uuid = cx
            .and_then(|cx| window.display(cx))
            .and_then(|d| d.uuid().ok())
            .or_else(|| self.last_window_geometry.and_then(|g| g.display_uuid));
        let geom = WindowGeometry {
            x: f32::from(rect.origin.x),
            y: f32::from(rect.origin.y),
            width: f32::from(rect.size.width),
            height: f32::from(rect.size.height),
            maximized,
            display_uuid,
        };
        if geom.is_valid() {
            self.last_window_geometry = Some(geom);
        }
    }

    pub(super) fn sync_window_title(&mut self, window: &mut Window) {
        let app_name = if cfg!(debug_assertions) {
            "File Manager (Dev)"
        } else {
            "File Manager"
        };
        let tab_title = self
            .active_tab()
            .map(|t| t.model.pane.location.tab_title())
            .unwrap_or_default();
        let desired = if tab_title.is_empty() {
            app_name.to_string()
        } else {
            format!("{app_name} - {tab_title}")
        };
        if self.last_window_title != desired {
            window.set_window_title(&desired);
            self.last_window_title = desired;
        }
    }

    pub fn save_session(&mut self, window: Option<&Window>, cx: &mut Context<Self>) {
        if let Some(w) = window {
            self.capture_window_geometry(w, None);
        }
        self.persist_session_snapshot(cx);
    }

    /// Writes this window's tabs, with those of the other open windows, to `session.json`. A
    /// file picker run never does: its one tab would replace the main windows' session.
    fn persist_session_snapshot(&mut self, cx: &mut Context<Self>) {
        if !self.settings.restore_tabs_on_startup
            || self.tabs.is_empty()
            || self.file_picker.is_some()
        {
            return;
        }
        let tabs: Vec<SavedPaneState> = self
            .tabs
            .iter()
            .map(|t| SavedPaneState {
                location: t.model.pane.location.clone(),
                view_mode: t.model.pane.view_mode,
                sort: t.model.pane.sort,
                show_hidden: t.model.pane.show_hidden,
            })
            .collect();
        let saved = SavedWindow {
            active_tab_index: self.active_tab_index.min(tabs.len().saturating_sub(1)),
            tabs,
            window: self.last_window_geometry,
        };
        let open = &mut cx.default_global::<OpenWindowSessions>().0;
        match open.iter_mut().find(|(id, _)| *id == self.window_id) {
            Some((_, entry)) => *entry = saved,
            None => open.push((self.window_id, saved)),
        }
        if let Err(err) = write_open_window_sessions(cx) {
            self.show_toast(err, ToastKind::Error, cx);
        }
    }

    pub fn toggle_restore_tabs_on_startup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.restore_tabs_on_startup = !self.settings.restore_tabs_on_startup;
        let saved = self.save_settings(cx);
        if self.settings.restore_tabs_on_startup {
            self.save_session(Some(window), cx);
        } else if saved {
            // Only once the setting is on disk: else the next start restores the old tabs
            // from a config that still says to. The windows' entries go too, so a window
            // closed meanwhile does not write them back.
            forget_all_window_sessions(cx);
            AppSession::clear();
        }
        cx.notify();
    }
}

/// The saved tabs of every open window, oldest window first: `session.json` holds them all.
#[derive(Default)]
pub(crate) struct OpenWindowSessions(Vec<(WindowId, SavedWindow)>);

impl Global for OpenWindowSessions {}

fn write_open_window_sessions(cx: &App) -> Result<(), String> {
    let session = AppSession {
        windows: cx
            .global::<OpenWindowSessions>()
            .0
            .iter()
            .map(|(_, saved)| saved.clone())
            .collect(),
        ..AppSession::default()
    };
    session.save()
}

/// Drops every window's entry: with restore off, nothing may write the session.
pub(super) fn forget_all_window_sessions(cx: &mut App) {
    cx.default_global::<OpenWindowSessions>().0.clear();
}

/// Drops a window the user closed while others stay open, so it does not come back at the next
/// start.
pub(crate) fn forget_window_session(window_id: WindowId, cx: &mut App) {
    let open = &mut cx.default_global::<OpenWindowSessions>().0;
    let before = open.len();
    open.retain(|(id, _)| *id != window_id);
    // Its window is closing, so no toast could show.
    if open.len() != before
        && let Err(err) = write_open_window_sessions(cx)
    {
        eprintln!("{err}");
    }
}
