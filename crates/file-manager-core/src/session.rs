use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config_toml::GroupBy;
use crate::entry::{SortSpec, ViewMode};
use crate::location::{Location, SearchScope};
use crate::settings::AppSettings;

const SESSION_SCHEMA_VERSION: u32 = 2;
const MAX_SAVED_TABS: usize = 8;

/// Persisted state of one explorer pane (location, layout mode, sort order, hidden visibility).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPaneState {
    pub location: Location,
    #[serde(default)]
    pub view_mode: ViewMode,
    #[serde(default)]
    pub sort: SortSpec,
    #[serde(default)]
    pub show_hidden: bool,
    /// Saved like the sort: a tab comes back grouped as it was.
    #[serde(default)]
    pub group_by: GroupBy,
}

/// Persisted desktop window bounds, maximized state, and owning display identifier.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub display_uuid: Option<Uuid>,
}

/// Minimal descriptor of an attached OS display in logical pixels for multi-monitor window restore.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayArea {
    pub uuid: Option<Uuid>,
    pub is_primary: bool,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub visible_x: f32,
    pub visible_y: f32,
    pub visible_width: f32,
    pub visible_height: f32,
}

impl DisplayArea {
    fn contains_point(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.width && py >= self.y && py < self.y + self.height
    }

    fn clamp_geometry(self, saved: WindowGeometry) -> WindowGeometry {
        let max_w = self.visible_width.max(640.0);
        let max_h = self.visible_height.max(420.0);
        let width = saved.width.clamp(640.0, max_w);
        let height = saved.height.clamp(420.0, max_h);
        let max_x = self.visible_x + (self.visible_width - width).max(0.0);
        let max_y = self.visible_y + (self.visible_height - height).max(0.0);
        let x = saved.x.clamp(self.visible_x, max_x);
        let y = saved.y.clamp(self.visible_y, max_y);
        WindowGeometry {
            x,
            y,
            width,
            height,
            maximized: saved.maximized,
            display_uuid: self.uuid,
        }
    }

    fn center_geometry(self, saved: WindowGeometry) -> WindowGeometry {
        let max_w = self.visible_width.max(640.0);
        let max_h = self.visible_height.max(420.0);
        let width = saved.width.clamp(640.0, max_w);
        let height = saved.height.clamp(420.0, max_h);
        let x = self.visible_x + ((self.visible_width - width) * 0.5).max(0.0);
        let y = self.visible_y + ((self.visible_height - height) * 0.5).max(0.0);
        WindowGeometry {
            x,
            y,
            width,
            height,
            maximized: saved.maximized,
            display_uuid: self.uuid,
        }
    }
}

/// Resolves which attached display should host a restored window and adjusts its geometry if the
/// original monitor was resized or disconnected so GPUI never rejects off-primary coordinates and
/// falls back to stretched `default_bounds()`.
pub fn resolve_window_restore(
    saved: WindowGeometry,
    displays: &[DisplayArea],
) -> Option<(usize, WindowGeometry)> {
    if !saved.is_valid() || displays.is_empty() {
        return None;
    }

    let center_x = saved.x + saved.width * 0.5;
    let center_y = saved.y + saved.height * 0.5;

    // 1. Exact UUID match when the saved center is also inside that display.
    if let Some(target_uuid) = saved.display_uuid
        && let Some(idx) = displays
            .iter()
            .position(|d| d.uuid == Some(target_uuid) && d.contains_point(center_x, center_y))
    {
        return Some((idx, saved));
    }

    // 2. For maximized windows moved between monitors (e.g. Win+Shift+Arrow), the OS may keep
    //    `rcNormalPosition` on the previous monitor while `display_uuid` tracks the active monitor.
    if saved.maximized
        && let Some(target_uuid) = saved.display_uuid
        && let Some(idx) = displays.iter().position(|d| d.uuid == Some(target_uuid))
    {
        return Some((idx, displays[idx].center_geometry(saved)));
    }

    // 3. Match whichever attached display contains the saved window center (handles secondary
    //    monitors with negative X/Y coordinates even for legacy session files without display_uuid).
    if let Some(idx) = displays
        .iter()
        .position(|d| d.contains_point(center_x, center_y))
    {
        return Some((idx, saved));
    }

    // 4. Saved display still exists, but window drifted outside its current bounds (e.g. resolution change).
    if let Some(target_uuid) = saved.display_uuid
        && let Some(idx) = displays.iter().position(|d| d.uuid == Some(target_uuid))
    {
        return Some((idx, displays[idx].clamp_geometry(saved)));
    }

    // 5. Original monitor was disconnected: re-center cleanly on the primary display preserving size.
    let primary_idx = displays.iter().position(|d| d.is_primary).unwrap_or(0);
    Some((primary_idx, displays[primary_idx].center_geometry(saved)))
}

impl WindowGeometry {
    /// Returns `true` when dimensions and coordinates are finite and usable on screen.
    pub fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width >= 640.0
            && self.height >= 420.0
            && self.width <= 16_384.0
            && self.height <= 16_384.0
            && self.x > -16_000.0
            && self.x < 16_000.0
            && self.y > -16_000.0
            && self.y < 16_000.0
    }
}

/// The tabs and bounds of one window.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    #[serde(default)]
    pub active_tab_index: usize,
    #[serde(default)]
    pub tabs: Vec<SavedPaneState>,
    #[serde(default)]
    pub window: Option<WindowGeometry>,
}

impl SavedWindow {
    /// Filters invalid coordinates, ephemeral search views, and stale deleted paths.
    fn sanitize(mut self) -> Self {
        self.window = self.window.filter(|g| g.is_valid());
        self.keep_first_tabs_and_the_active_one();
        for tab in &mut self.tabs {
            tab.location = sanitize_location(tab.location.clone());
        }
        self
    }

    /// Keeps the first [`MAX_SAVED_TABS`] tabs; an active tab past them takes the last place.
    fn keep_first_tabs_and_the_active_one(&mut self) {
        let active = self.active_tab_index.min(self.tabs.len().saturating_sub(1));
        if active >= MAX_SAVED_TABS {
            self.tabs.swap(MAX_SAVED_TABS - 1, active);
        }
        self.tabs.truncate(MAX_SAVED_TABS);
        self.active_tab_index = active.min(MAX_SAVED_TABS - 1);
    }
}

/// Full serialized workspace session stored at `<config_dir>/session.json`: every open window,
/// oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSession {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub windows: Vec<SavedWindow>,
}

fn default_version() -> u32 {
    SESSION_SCHEMA_VERSION
}

impl Default for AppSession {
    fn default() -> Self {
        Self {
            version: SESSION_SCHEMA_VERSION,
            windows: Vec::new(),
        }
    }
}

impl AppSession {
    /// Returns `<config_dir>/session.json`.
    pub fn session_path() -> PathBuf {
        AppSettings::config_dir().join("session.json")
    }

    /// Loads and sanitizes the persisted workspace session; `None` when there is none.
    pub fn load() -> Result<Option<Self>, String> {
        Self::load_from(&Self::session_path())
    }

    /// Loads the session at `path`. A file that cannot be parsed is renamed to
    /// `<name>.invalid`, so the next save does not destroy what may be recovered from it.
    fn load_from(path: &Path) -> Result<Option<Self>, String> {
        let raw = match std::fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
        };
        let parsed: Self = match serde_json::from_str(&raw) {
            Ok(parsed) => parsed,
            Err(e) => {
                let mut kept = path.as_os_str().to_owned();
                kept.push(".invalid");
                let kept = PathBuf::from(kept);
                return Err(match std::fs::rename(path, &kept) {
                    Ok(()) => format!(
                        "Saved tabs not restored: {} is invalid ({e}); it is kept as {}",
                        path.display(),
                        kept.display()
                    ),
                    Err(rename) => format!(
                        "Saved tabs not restored: {} is invalid ({e}), and keeping it as {} \
                         failed: {rename}",
                        path.display(),
                        kept.display()
                    ),
                });
            }
        };
        let clean = parsed.sanitize();
        Ok((!clean.windows.is_empty()).then_some(clean))
    }

    /// Writes the session atomically via a temporary sibling file so crashes never corrupt state.
    pub fn save(&self) -> Result<(), String> {
        let path = Self::session_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating session directory: {e}"))?;
        }
        let body = self.to_json()?;
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        let written = crate::settings::write_synced(&tmp, body.as_bytes())
            .map_err(|e| format!("Failed writing session temp file: {e}"))
            .and_then(|()| {
                std::fs::rename(&tmp, &path)
                    .map_err(|e| format!("Failed replacing session file: {e}"))
            });
        if written.is_err() {
            crate::settings::remove_temp_file(&tmp);
        }
        written
    }

    /// The session as JSON. JSON holds only UTF-8, so a tab whose path is not valid UTF-8 is
    /// saved at its deepest UTF-8 ancestor folder — for an archive tab, the deepest UTF-8
    /// ancestor of the inner folder, or the archive root when none is valid (a search there
    /// restores to Home, as every search does). A tab on a file inside an archive is saved at
    /// its folder: the exact stored-name key does not survive JSON, and only folder locations
    /// are saved.
    fn to_json(&self) -> Result<String, String> {
        let mut session = self.clone();
        for tab in session.windows.iter_mut().flat_map(|w| &mut w.tabs) {
            tab.location = saved_location(std::mem::replace(&mut tab.location, Location::Trash));
        }
        serde_json::to_string_pretty(&session)
            .map_err(|e| format!("Failed serializing session: {e}"))
    }

    /// Removes any saved session file (used when session restore is disabled).
    pub fn clear() {
        if let Err(e) = std::fs::remove_file(Self::session_path())
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("file-manager: failed to remove the saved session: {e}");
        }
    }

    /// Sanitizes every window and drops the ones left with no tabs and no bounds.
    pub fn sanitize(mut self) -> Self {
        self.version = SESSION_SCHEMA_VERSION;
        self.windows = self
            .windows
            .into_iter()
            .map(SavedWindow::sanitize)
            .filter(|w| !w.tabs.is_empty() || w.window.is_some())
            .collect();
        self
    }
}

/// The location that goes to disk: a file inside an archive becomes its folder (the exact
/// stored-name key does not survive JSON), the rest keeps its UTF-8 form.
fn saved_location(loc: Location) -> Location {
    match &loc {
        Location::Archive {
            archive_path,
            inner_path,
        } if inner_path.file_key().is_some() => Location::archive(
            archive_path,
            inner_path.as_path().parent().unwrap_or(Path::new("")),
        ),
        _ => utf8_location(loc),
    }
}

fn utf8_location(loc: Location) -> Location {
    match &loc {
        Location::Local(path)
        | Location::Archive {
            archive_path: path, ..
        } if path.to_str().is_none() => Location::local(deepest_utf8_ancestor(path)),
        Location::Archive {
            archive_path,
            inner_path,
        } if inner_path.as_path().to_str().is_none() => {
            Location::archive(archive_path, deepest_utf8_ancestor(inner_path.as_path()))
        }
        Location::Search {
            scope: SearchScope::Folder(path),
            ..
        } if path.to_str().is_none() => Location::home(),
        _ => loc,
    }
}

fn deepest_utf8_ancestor(path: &Path) -> &Path {
    path.ancestors()
        .find(|a| a.to_str().is_some())
        .unwrap_or(Path::new("/"))
}

fn sanitize_location(loc: Location) -> Location {
    match loc {
        Location::Trash => Location::Trash,
        Location::Local(path) => {
            if path.is_dir() {
                return Location::Local(path);
            }
            let mut cur = path.as_path();
            while let Some(parent) = cur.parent() {
                if parent.is_dir() {
                    return Location::local(parent);
                }
                cur = parent;
            }
            Location::home()
        }
        Location::Archive {
            archive_path,
            inner_path,
        } => {
            if archive_path.is_file() {
                Location::Archive {
                    archive_path,
                    inner_path,
                }
            } else if let Some(parent) = archive_path.parent()
                && parent.is_dir()
            {
                Location::local(parent)
            } else {
                Location::home()
            }
        }
        Location::Search { .. } | Location::DiskAnalyzer => Location::home(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invalid_session_file_is_kept_aside_and_reported() {
        let dir = std::env::temp_dir().join(format!("fm-session-invalid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.json");
        assert_eq!(AppSession::load_from(&path), Ok(None));
        std::fs::write(&path, b"{\"version\": 2, \"windows\": [").unwrap();
        let err = AppSession::load_from(&path).unwrap_err();
        let kept = std::fs::read(dir.join("session.json.invalid"));
        let gone = !path.exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(err.starts_with("Saved tabs not restored:"), "{err}");
        assert_eq!(kept.unwrap(), b"{\"version\": 2, \"windows\": [");
        assert!(gone);
    }

    #[test]
    fn a_tab_in_a_non_utf8_folder_is_saved_at_its_utf8_ancestor() {
        use std::os::unix::ffi::OsStrExt;
        let bad = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/ok/bad\xffdir/sub"));
        use std::ffi::OsStr;
        let archive_file = "/tmp/pack.tar";
        let tab = |location| SavedPaneState {
            location,
            view_mode: ViewMode::Details,
            sort: SortSpec::default(),
            show_hidden: false,
            group_by: GroupBy::None,
        };
        let session = AppSession {
            windows: vec![SavedWindow {
                tabs: vec![
                    tab(Location::local(&bad)),
                    tab(Location::local("/tmp/ok")),
                    tab(Location::archive(
                        archive_file,
                        OsStr::from_bytes(b"ok/bad\xff/sub"),
                    )),
                    tab(Location::archive(
                        archive_file,
                        OsStr::from_bytes(b"bad\xff/sub"),
                    )),
                    tab(Location::archive(archive_file, "docs/img")),
                ],
                ..SavedWindow::default()
            }],
            ..AppSession::default()
        };
        let restored: AppSession = serde_json::from_str(&session.to_json().unwrap()).unwrap();
        let locations: Vec<Location> = restored.windows[0]
            .tabs
            .iter()
            .map(|t| t.location.clone())
            .collect();
        assert_eq!(
            locations,
            [
                Location::local("/tmp/ok"),
                Location::local("/tmp/ok"),
                Location::archive(archive_file, "ok"),
                Location::archive(archive_file, ""),
                Location::archive(archive_file, "docs/img"),
            ]
        );
    }

    #[test]
    fn a_tab_on_an_archive_file_is_saved_at_its_folder() {
        let file = Location::Archive {
            archive_path: "/tmp/pack.zip".into(),
            inner_path: crate::location::ArchivePath::file(r"sub\note.txt", b"sub\\note.txt"),
        };
        let tab = |location| SavedPaneState {
            location,
            view_mode: ViewMode::Details,
            sort: SortSpec::default(),
            show_hidden: false,
            group_by: GroupBy::None,
        };
        let session = AppSession {
            windows: vec![SavedWindow {
                tabs: vec![
                    tab(file),
                    tab(Location::archive("/tmp/pack.zip", "docs/img")),
                ],
                ..SavedWindow::default()
            }],
            ..AppSession::default()
        };
        let json = session.to_json().unwrap();
        let restored: AppSession = serde_json::from_str(&json).unwrap();
        let locations: Vec<Location> = restored.windows[0]
            .tabs
            .iter()
            .map(|t| t.location.clone())
            .collect();
        assert_eq!(
            locations,
            [
                Location::archive("/tmp/pack.zip", "sub"),
                Location::archive("/tmp/pack.zip", "docs/img"),
            ]
        );
        assert!(!json.contains("note.txt"), "{json}");
    }

    /// User decision 2026-12-11: at most 8 tabs per window are restored (was 32); an active tab
    /// past them is kept, as the last one.
    #[test]
    fn a_window_restores_its_first_eight_tabs_and_the_active_one() {
        let root = std::env::temp_dir().join(format!("fm-session-cap-{}", std::process::id()));
        let dir = |i: usize| root.join(format!("t{i}"));
        (0..12).for_each(|i| std::fs::create_dir_all(dir(i)).unwrap());
        let tab = |i: usize| SavedPaneState {
            location: Location::local(dir(i)),
            view_mode: ViewMode::Details,
            sort: SortSpec::default(),
            show_hidden: false,
            group_by: GroupBy::None,
        };
        let restored = |active_tab_index: usize| {
            let window = SavedWindow {
                active_tab_index,
                tabs: (0..12).map(tab).collect(),
                window: None,
            }
            .sanitize();
            let tabs: Vec<Location> = window.tabs.into_iter().map(|t| t.location).collect();
            (tabs, window.active_tab_index)
        };
        let first = |n: usize| (0..n).map(|i| Location::local(dir(i))).collect::<Vec<_>>();
        let (early, late) = (restored(3), restored(10));
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(early, (first(8), 3));
        let mut with_active = first(7);
        with_active.push(Location::local(dir(10)));
        assert_eq!(late, (with_active, 7));
    }

    /// User-approved 2026-12-11: a restored tab started ungrouped whatever it showed.
    #[test]
    fn a_tab_keeps_its_group_by() {
        let saved = SavedPaneState {
            location: Location::local(std::env::temp_dir()),
            view_mode: ViewMode::Details,
            sort: SortSpec::default(),
            show_hidden: false,
            group_by: GroupBy::DateModified,
        };
        let json = serde_json::to_string(&saved).unwrap();
        let restored: SavedPaneState = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.group_by, GroupBy::DateModified);
        // A session saved before tabs kept it loads ungrouped.
        let older = json.replace(",\"group_by\":\"date_modified\"", "");
        assert_ne!(older, json);
        let restored: SavedPaneState = serde_json::from_str(&older).unwrap();
        assert_eq!(restored.group_by, GroupBy::None);
    }

    #[test]
    fn columns_session_round_trip() {
        let saved = SavedPaneState {
            location: Location::local(std::env::temp_dir()),
            view_mode: ViewMode::Columns,
            sort: SortSpec::default(),
            show_hidden: false,
            group_by: GroupBy::None,
        };
        let json = serde_json::to_string(&saved).unwrap();
        let restored: SavedPaneState = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.view_mode, ViewMode::Columns);
        assert_eq!(restored.location, saved.location);
    }

    #[test]
    fn round_trips_and_sanitizes_session_state() {
        let existing_dir = std::env::temp_dir();
        let stale_dir = existing_dir.join("__file_manager_nonexistent_folder_9999__");

        let first = SavedWindow {
            active_tab_index: 5,
            tabs: vec![
                SavedPaneState {
                    location: Location::local(&stale_dir),
                    view_mode: ViewMode::Grid,
                    sort: SortSpec::default(),
                    show_hidden: true,
                    group_by: GroupBy::None,
                },
                SavedPaneState {
                    location: Location::Search {
                        query: "ext:rs".to_string(),
                        scope: SearchScope::Global,
                    },
                    view_mode: ViewMode::Details,
                    sort: SortSpec::default(),
                    show_hidden: false,
                    group_by: GroupBy::None,
                },
            ],
            window: Some(WindowGeometry {
                x: 120.0,
                y: 80.0,
                width: 1440.0,
                height: 900.0,
                maximized: false,
                display_uuid: None,
            }),
        };
        let second = SavedWindow {
            tabs: vec![SavedPaneState {
                location: Location::local(&existing_dir),
                view_mode: ViewMode::Columns,
                sort: SortSpec::default(),
                show_hidden: false,
                group_by: GroupBy::None,
            }],
            ..SavedWindow::default()
        };
        let session = AppSession {
            windows: vec![first, SavedWindow::default(), second],
            ..AppSession::default()
        };

        let json = serde_json::to_string(&session).unwrap();
        let parsed = serde_json::from_str::<AppSession>(&json)
            .unwrap()
            .sanitize();
        // The window with no tabs and no bounds is dropped; the others keep their order.
        assert_eq!(parsed.windows.len(), 2);
        let first = &parsed.windows[0];
        assert_eq!(first.active_tab_index, 1);
        assert_eq!(first.tabs[0].view_mode, ViewMode::Grid);
        // A stale path falls back cleanly to its existing parent (`existing_dir`).
        assert_eq!(first.tabs[0].location, Location::local(&existing_dir));
        // Ephemeral search tab sanitizes back to the home folder.
        assert_eq!(first.tabs[1].location, Location::home());
        assert!(first.window.unwrap().is_valid());
        assert_eq!(parsed.windows[1].tabs[0].view_mode, ViewMode::Columns);

        let bad_geom = WindowGeometry {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
            maximized: false,
            display_uuid: None,
        };
        assert!(!bad_geom.is_valid());
    }

    #[test]
    fn resolves_multi_monitor_restore_including_negative_secondary_and_disconnect() {
        let id_primary = Uuid::from_u128(1);
        let id_left = Uuid::from_u128(2);
        let primary = DisplayArea {
            uuid: Some(id_primary),
            is_primary: true,
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
            visible_x: 0.0,
            visible_y: 0.0,
            visible_width: 1920.0,
            visible_height: 1040.0,
        };
        let left_monitor = DisplayArea {
            uuid: Some(id_left),
            is_primary: false,
            x: -1920.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
            visible_x: -1920.0,
            visible_y: 0.0,
            visible_width: 1920.0,
            visible_height: 1040.0,
        };
        let dual = [primary, left_monitor];

        // Window closed on left secondary monitor (negative X), even without display_uuid saved.
        let on_left = WindowGeometry {
            x: -1700.0,
            y: 90.0,
            width: 1360.0,
            height: 860.0,
            maximized: false,
            display_uuid: None,
        };
        let (idx, restored) = resolve_window_restore(on_left, &dual).unwrap();
        assert_eq!(idx, 1);
        assert_eq!(restored.x, -1700.0);
        assert_eq!(restored.width, 1360.0);
        assert_eq!(restored.height, 860.0);

        // Maximized window shifted to left monitor whose normal rect still points to primary.
        let max_on_left = WindowGeometry {
            x: 180.0,
            y: 80.0,
            width: 1400.0,
            height: 860.0,
            maximized: true,
            display_uuid: Some(id_left),
        };
        let (idx_max, restored_max) = resolve_window_restore(max_on_left, &dual).unwrap();
        assert_eq!(idx_max, 1);
        assert!(restored_max.maximized);
        assert!(restored_max.x < 0.0);

        // Secondary monitor unplugged: re-centers on primary keeping user's 1360x860 size.
        let (idx_fb, restored_fb) = resolve_window_restore(on_left, &[primary]).unwrap();
        assert_eq!(idx_fb, 0);
        assert_eq!(restored_fb.width, 1360.0);
        assert_eq!(restored_fb.height, 860.0);
        assert_eq!(restored_fb.x, 280.0);
        assert_eq!(restored_fb.y, 90.0);
    }
}
