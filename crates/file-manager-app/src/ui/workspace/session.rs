//! Window geometry and session persistence.

use super::*;

fn window_title(app_name: &str, title: String) -> String {
    if title.is_empty() {
        return app_name.to_owned();
    }
    let title = crate::ui::single_line_name(title.into());
    format!("{app_name} - {title}")
}

#[test]
fn desktop_title_shows_line_breaks_like_the_tab() {
    assert_eq!(
        window_title("File Manager", "line\r\nbreak".into()),
        "File Manager - line␍␊break"
    );
    assert_eq!(
        window_title("File Manager (Dev)", String::new()),
        "File Manager (Dev)"
    );
}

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
        let desired = window_title(app_name, tab_title);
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

    /// Saves the session as the app quits. A toast would not be seen, so a failure goes to
    /// stderr.
    pub fn save_session_at_quit(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.capture_window_geometry(window, None);
        if self.record_session_snapshot(cx)
            && let Err(err) = write_open_window_sessions(cx)
        {
            eprintln!("file-manager: the session was not saved at quit: {err}");
        }
    }

    /// Writes this window's tabs, with those of the other open windows, to `session.json`.
    fn persist_session_snapshot(&mut self, cx: &mut Context<Self>) {
        if self.record_session_snapshot(cx)
            && let Err(err) = write_open_window_sessions(cx)
        {
            self.show_toast(err, ToastKind::Error, cx);
        }
    }

    /// Puts this window's tabs in the shared session without writing it; `false` when this
    /// window is not saved. A file picker run never is: its one tab would replace the main
    /// windows' session.
    pub(super) fn record_session_snapshot(&mut self, cx: &mut App) -> bool {
        if !self.settings.restore_tabs_on_startup
            || self.tabs.is_empty()
            || self.file_picker.is_some()
            || !owns_session_file(cx)
        {
            return false;
        }
        let tabs = self.saved_tabs();
        let saved = SavedWindow {
            active_tab_index: self.active_tab_index.min(tabs.len().saturating_sub(1)),
            tabs,
            window: self.last_window_geometry,
        };
        let open = &mut cx.default_global::<OpenWindowSessions>().windows;
        match open.iter_mut().find(|(id, _)| *id == self.window_id) {
            Some((_, entry)) => *entry = saved,
            None => open.push((self.window_id, saved)),
        }
        true
    }

    pub(crate) fn saved_tabs(&self) -> Vec<SavedPaneState> {
        self.tabs
            .iter()
            .map(|t| SavedPaneState {
                location: t
                    .ui
                    .missing_saved_location
                    .as_ref()
                    .unwrap_or(&t.model.pane.location)
                    .clone(),
                view_mode: t.model.pane.view_mode,
                sort: t.model.pane.sort,
                show_hidden: t.model.pane.show_hidden,
                group_by: t.model.pane.group_by,
            })
            .collect()
    }

    pub fn toggle_restore_tabs_on_startup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.restore_tabs_on_startup = !self.settings.restore_tabs_on_startup;
        if !self.save_settings(cx) {
            return;
        }
        self.sync_session_preference(window, cx);
        cx.notify();
    }

    /// Apply a saved or reloaded preference. Forget all windows so a later close cannot
    /// write the old tabs back after session restore is disabled.
    pub(super) fn sync_session_preference(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.restore_tabs_on_startup {
            self.save_session(Some(window), cx);
        } else {
            forget_all_window_sessions(cx);
        }
    }
}

/// The saved tabs of every open window, oldest window first: `session.json` holds them all.
#[derive(Default)]
pub(crate) struct OpenWindowSessions {
    windows: Vec<(WindowId, SavedWindow)>,
    /// Saved windows still opening at startup. Until they are all open the file is not
    /// written: it holds them, and a write without them would lose them if the app were killed.
    restoring: usize,
    /// Another process owns `session.json` (this one runs `--standalone`, or could not use the
    /// single-instance socket): this one never writes it, which would replace that one's windows.
    secondary: bool,
}

impl Global for OpenWindowSessions {}

fn write_open_window_sessions(cx: &App) -> Result<(), String> {
    let open = cx.global::<OpenWindowSessions>();
    if open.restoring > 0 || open.secondary {
        return Ok(());
    }
    let session = AppSession {
        windows: open
            .windows
            .iter()
            .map(|(_, saved)| saved.clone())
            .collect(),
        ..AppSession::default()
    };
    session.save()
}

/// Drops every window's entry and the saved session: with restore off, nothing may write it.
fn forget_all_window_sessions(cx: &mut App) {
    let open = cx.default_global::<OpenWindowSessions>();
    open.windows.clear();
    if !open.secondary {
        AppSession::clear();
    }
}

/// This process does not own `session.json`: it neither reads nor writes it.
pub(crate) fn mark_secondary_process(cx: &mut App) {
    cx.default_global::<OpenWindowSessions>().secondary = true;
}

/// Whether this process may read `session.json`: loading a damaged one renames it aside, which
/// only its owner may do.
pub(crate) fn owns_session_file(cx: &App) -> bool {
    cx.try_global::<OpenWindowSessions>()
        .is_none_or(|open| !open.secondary)
}

/// Startup is about to open `count` saved windows.
pub(crate) fn begin_window_restore(count: usize, cx: &mut App) {
    cx.default_global::<OpenWindowSessions>().restoring = count;
}

/// One saved window has opened (or failed to). After the last one, the session is written with
/// every window, and any change made meanwhile.
pub(crate) fn end_window_restore(cx: &mut App) -> Result<(), String> {
    let open = cx.default_global::<OpenWindowSessions>();
    open.restoring = open.restoring.saturating_sub(1);
    if open.restoring > 0 || open.windows.is_empty() {
        return Ok(());
    }
    write_open_window_sessions(cx)
}

/// Drops a window the user closed while others stay open, so it does not come back at the next
/// start.
pub(crate) fn forget_window_session(window_id: WindowId, cx: &mut App) {
    let open = &mut cx.default_global::<OpenWindowSessions>().windows;
    let before = open.len();
    open.retain(|(id, _)| *id != window_id);
    // Its window is closing, so no toast could show.
    if open.len() != before
        && let Err(err) = write_open_window_sessions(cx)
    {
        eprintln!("file-manager: {err}");
    }
}
