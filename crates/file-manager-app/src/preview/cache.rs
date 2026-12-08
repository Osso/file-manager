//! Thumbnail and system icon cache keys and storage.

use super::*;

/// Cache key uniquely identifying a rendered thumbnail by path, timestamp, pixel dimension,
/// and whether Shell icon fallback was permitted.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThumbnailKey {
    pub path: PathBuf,
    pub modified_secs: i64,
    pub size_px: i32,
    pub icon_fallback: bool,
}

/// Cache key uniquely identifying a native Windows system icon.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SystemIconKey {
    /// Per-file or special/custom folder icon (`.exe`, `.lnk`, `.ico`, `.url`, `desktop.ini`).
    Path {
        path: PathBuf,
        modified_secs: i64,
        size_px: i32,
    },
    /// Extension-shared Windows file-type icon (e.g. `"dll"`, `"pdf"`, `""`).
    Extension { ext: String, size_px: i32 },
    /// Standard generic Windows folder icon.
    GenericFolder { size_px: i32 },
}

/// Extensions whose Windows Shell icon can differ per file rather than being shared by file type.
const PER_FILE_ICON_EXTENSIONS: &[&str] = &[
    "exe",
    "lnk",
    "ico",
    "cur",
    "ani",
    "url",
    "scr",
    "cpl",
    "msc",
    "appref-ms",
    "pif",
    "library-ms",
];

/// Determines the deduplicated cache key and platform lookup request for `entry` under
/// `icon_style`, or returns `None` when File Manager's built-in Lucide icon should be rendered.
pub fn resolve_system_icon_target(
    entry: &FileEntry,
    icon_style: IconStyle,
    size_px: i32,
) -> Option<(SystemIconKey, SystemIconRequest)> {
    if entry.is_dir() {
        if !icon_style.uses_system_folder_icons() {
            return None;
        }
        // Windows only reads `desktop.ini` custom/special folder icons (Desktop, Downloads,
        // Pictures, OneDrive, custom folders) on directories marked READONLY or SYSTEM.
        // All regular folders share a single cached generic Windows folder icon.
        let may_have_custom_icon = entry
            .flags
            .intersects(EntryFlags::IS_READONLY | EntryFlags::IS_SYSTEM | EntryFlags::IS_SYMLINK);
        if may_have_custom_icon && let Some(local) = entry.location.as_local_path() {
            let path = local.to_path_buf();
            return Some((
                SystemIconKey::Path {
                    path: path.clone(),
                    modified_secs: entry.modified_secs,
                    size_px,
                },
                SystemIconRequest::Path(path),
            ));
        }
        return Some((
            SystemIconKey::GenericFolder { size_px },
            SystemIconRequest::GenericFolder,
        ));
    }

    if !icon_style.uses_system_file_icons() {
        return None;
    }

    let ext_lower = entry.extension.trim().to_ascii_lowercase();
    let per_file = PER_FILE_ICON_EXTENSIONS.contains(&ext_lower.as_str())
        || entry.flags.contains(EntryFlags::IS_SYMLINK);
    if per_file && let Some(local) = entry.location.as_local_path() {
        let path = local.to_path_buf();
        return Some((
            SystemIconKey::Path {
                path: path.clone(),
                modified_secs: entry.modified_secs,
                size_px,
            },
            SystemIconRequest::Path(path),
        ));
    }

    Some((
        SystemIconKey::Extension {
            ext: ext_lower.clone(),
            size_px,
        },
        SystemIconRequest::Extension(ext_lower),
    ))
}

/// Bounded in-memory cache of native Windows system icons (`RenderImage`s) preventing duplicate
/// COM STA lookups and returning evicted GPU images for clean disposal.
pub struct SystemIconCache {
    max_entries: usize,
    entries: HashMap<SystemIconKey, Option<Arc<RenderImage>>>,
    order: VecDeque<SystemIconKey>,
    in_flight: HashSet<SystemIconKey>,
}

impl Default for SystemIconCache {
    fn default() -> Self {
        Self::new(600)
    }
}

impl SystemIconCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            entries: HashMap::with_capacity(max_entries),
            order: VecDeque::with_capacity(max_entries),
            in_flight: HashSet::new(),
        }
    }

    /// Returns `Some(Some(img))` if cached, `Some(None)` if lookup failed, or `None` if uncached.
    pub fn get(&self, key: &SystemIconKey) -> Option<&Option<Arc<RenderImage>>> {
        self.entries.get(key)
    }

    /// Marks `key` as in-flight if neither cached nor already requested.
    pub fn try_mark_in_flight(&mut self, key: SystemIconKey) -> bool {
        if self.entries.contains_key(&key) || self.in_flight.contains(&key) {
            return false;
        }
        self.in_flight.insert(key);
        true
    }

    /// Stores a completed icon lookup and returns any evicted `RenderImage` so the caller can
    /// release its GPU texture via `window.drop_image`.
    pub fn insert(
        &mut self,
        key: SystemIconKey,
        image: Option<Arc<RenderImage>>,
    ) -> Option<Arc<RenderImage>> {
        self.in_flight.remove(&key);
        if let Some(slot) = self.entries.get_mut(&key) {
            return std::mem::replace(slot, image);
        }
        let mut evicted_img = None;
        while self.entries.len() >= self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                if let Some(old_val) = self.entries.remove(&oldest)
                    && old_val.is_some()
                {
                    evicted_img = old_val;
                }
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, image);
        evicted_img
    }

    /// Clears all cached and in-flight system icons and returns previously cached GPU images
    /// so the caller can dispose them cleanly via `window.drop_image`.
    pub fn clear_and_drain_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.order.clear();
        self.in_flight.clear();
        self.entries.drain().filter_map(|(_, img)| img).collect()
    }
}

/// Bounded in-memory LRU-ish thumbnail store preventing duplicate COM Shell lookups.
pub struct ThumbnailCache {
    max_entries: usize,
    entries: HashMap<ThumbnailKey, Option<Arc<RenderImage>>>,
    order: VecDeque<ThumbnailKey>,
    in_flight: HashSet<ThumbnailKey>,
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self::new(400)
    }
}

impl ThumbnailCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            entries: HashMap::with_capacity(max_entries),
            order: VecDeque::with_capacity(max_entries),
            in_flight: HashSet::new(),
        }
    }

    /// Returns `Some(Some(img))` if cached with image, `Some(None)` if lookup returned no image,
    /// or `None` if not yet fetched.
    pub fn get(&self, key: &ThumbnailKey) -> Option<&Option<Arc<RenderImage>>> {
        self.entries.get(key)
    }

    /// Marks `key` as in-flight if neither cached nor already requested.
    pub fn try_mark_in_flight(&mut self, key: ThumbnailKey) -> bool {
        if self.entries.contains_key(&key) || self.in_flight.contains(&key) {
            return false;
        }
        self.in_flight.insert(key);
        true
    }

    /// Stores a completed lookup result and evicts the oldest entry when full.
    pub fn insert(&mut self, key: ThumbnailKey, image: Option<Arc<RenderImage>>) {
        self.in_flight.remove(&key);
        if let Some(slot) = self.entries.get_mut(&key) {
            *slot = image;
            return;
        }
        while self.entries.len() >= self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, image);
    }

    /// Clears cached and in-flight entries that allowed Shell icon fallback (preserving pure
    /// content thumbnails) and returns their GPU images for clean disposal.
    pub fn clear_icon_fallbacks_and_drain_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.order.retain(|k| !k.icon_fallback);
        self.in_flight.retain(|k| !k.icon_fallback);
        let fallback_keys: Vec<ThumbnailKey> = self
            .entries
            .keys()
            .filter(|k| k.icon_fallback)
            .cloned()
            .collect();
        let mut drained = Vec::with_capacity(fallback_keys.len());
        for key in fallback_keys {
            if let Some(Some(img)) = self.entries.remove(&key) {
                drained.push(img);
            }
        }
        drained
    }

    /// Clears all cached and in-flight thumbnails and returns their GPU images for disposal
    /// (used when hiding the pre-warmed window to the background to keep idle RAM/VRAM low).
    pub fn clear_and_drain_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.order.clear();
        self.in_flight.clear();
        self.entries.drain().filter_map(|(_, img)| img).collect()
    }
}
