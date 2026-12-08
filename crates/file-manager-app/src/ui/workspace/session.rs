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
        let desired = match self
            .active_tab()
            .map(|t| t.model.active_pane_ref().location.clone())
        {
            Some(Location::Home) | None => app_name.to_string(),
            Some(loc) => {
                let tab_title = loc.tab_title();
                if tab_title.is_empty() || tab_title.eq_ignore_ascii_case("Home") {
                    app_name.to_string()
                } else {
                    format!("{app_name} - {tab_title}")
                }
            }
        };
        if self.last_window_title != desired {
            window.set_window_title(&desired);
            self.last_window_title = desired;
        }
    }

    pub fn save_session(&mut self, window: Option<&Window>) {
        if let Some(w) = window {
            self.capture_window_geometry(w, None);
        }
        self.persist_session_snapshot();
    }

    pub(super) fn persist_session_snapshot(&self) {
        if !self.settings.restore_tabs_on_startup || self.tabs.is_empty() {
            return;
        }
        let tabs: Vec<SavedTabState> = self
            .tabs
            .iter()
            .map(|t| SavedTabState {
                split_enabled: t.model.split_enabled,
                active_pane: t.model.active_pane,
                left: SavedPaneState {
                    location: t.model.left.location.clone(),
                    view_mode: t.model.left.view_mode,
                    sort: t.model.left.sort,
                    show_hidden: t.model.left.show_hidden,
                },
                right: t.model.right.as_ref().map(|r| SavedPaneState {
                    location: r.location.clone(),
                    view_mode: r.view_mode,
                    sort: r.sort,
                    show_hidden: r.show_hidden,
                }),
            })
            .collect();
        let session = AppSession {
            version: 1,
            active_tab_index: self.active_tab_index.min(tabs.len().saturating_sub(1)),
            tabs,
            window: self.last_window_geometry,
        };
        let _ = session.save();
    }

    pub fn toggle_restore_tabs_on_startup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.restore_tabs_on_startup = !self.settings.restore_tabs_on_startup;
        let _ = self.settings.save();
        if self.settings.restore_tabs_on_startup {
            self.save_session(Some(window));
        } else {
            AppSession::clear();
        }
        cx.notify();
    }
}
