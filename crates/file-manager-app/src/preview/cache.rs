//! Thumbnail and system icon cache keys and storage.

use super::*;

/// Cache key uniquely identifying a rendered thumbnail by path, timestamp, file size, pixel
/// dimension, and whether Shell icon fallback was permitted. The size tells apart two versions
/// written within one second (the time has whole seconds only), such as a half-written image
/// whose thumbnail failed and the finished one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThumbnailKey {
    pub path: PathBuf,
    pub modified_secs: i64,
    pub file_size: u64,
    pub size_px: i32,
    pub icon_fallback: bool,
}

/// Cache key identifying a themed system icon.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SystemIconKey {
    /// File-type icon shared by all files with this extension (e.g. `"pdf"`, `""`).
    Extension { ext: String, size_px: i32 },
    /// Generic folder icon.
    GenericFolder { size_px: i32 },
}

/// Determines the deduplicated cache key and platform lookup request for `entry` under
/// `icon_style`, or returns `None` when File Manager's built-in Lucide icon should be rendered.
pub fn resolve_system_icon_target(
    entry: &FileEntry,
    icon_style: IconStyle,
    size_px: i32,
) -> Option<(SystemIconKey, SystemIconRequest)> {
    if entry.is_dir() {
        return icon_style.uses_system_folder_icons().then_some((
            SystemIconKey::GenericFolder { size_px },
            SystemIconRequest::GenericFolder,
        ));
    }
    if !icon_style.uses_system_file_icons() {
        return None;
    }
    let ext = entry.extension.trim().to_ascii_lowercase();
    Some((
        SystemIconKey::Extension {
            ext: ext.clone(),
            size_px,
        },
        SystemIconRequest::Extension(ext),
    ))
}

/// Bounded in-memory cache of themed system icons (`RenderImage`s) preventing duplicate
/// lookups and returning evicted GPU images for clean disposal.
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

    /// Stores a completed lookup result, evicting the oldest entries when full. Returns the
    /// images it replaced or evicted so the caller can release their GPU textures with
    /// `window.drop_image`.
    pub fn insert(
        &mut self,
        key: ThumbnailKey,
        image: Option<Arc<RenderImage>>,
    ) -> Vec<Arc<RenderImage>> {
        self.in_flight.remove(&key);
        if let Some(slot) = self.entries.get_mut(&key) {
            return std::mem::replace(slot, image).into_iter().collect();
        }
        let mut released = Vec::new();
        while self.entries.len() >= self.max_entries {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            released.extend(self.entries.remove(&oldest).flatten());
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, image);
        released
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
}
