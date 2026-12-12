//! Thumbnail and system icon cache keys and storage.

use super::*;
use std::cell::RefCell;
use std::hash::Hash;

/// Identifies a content thumbnail by path, preview stamp, and pixel dimension.
/// The local stamp includes inode change time (`ctime`), so it can distinguish
/// equal-size edits even when the modification time (`mtime`) is restored.
/// On reload, links use the target's stamp.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThumbnailKey {
    pub path: PathBuf,
    pub stamp: PreviewStamp,
    pub size_px: i32,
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

pub type SystemIconCache = ImageCache<SystemIconKey>;
pub type ThumbnailCache = ImageCache<ThumbnailKey>;

/// Bounded FIFO of decoded images and completed misses. Pending lookups do not
/// occupy a slot until the worker returns.
pub struct ImageCache<K> {
    max_entries: usize,
    entries: HashMap<K, Option<Arc<RenderImage>>>,
    order: VecDeque<K>,
    // Rendering can queue a lookup while borrowing the pane's entries. Only
    // the pending set changes here; results still require exclusive access.
    in_flight: RefCell<HashSet<K>>,
}

impl<K: Clone + Eq + Hash> ImageCache<K> {
    pub fn new(max_entries: usize) -> Self {
        assert!(max_entries > 0, "image cache needs at least one slot");
        Self {
            max_entries,
            entries: HashMap::with_capacity(max_entries),
            order: VecDeque::with_capacity(max_entries),
            in_flight: RefCell::default(),
        }
    }

    /// `Some(None)` is a completed miss. `None` means no result yet.
    pub fn get(&self, key: &K) -> Option<&Option<Arc<RenderImage>>> {
        self.entries.get(key)
    }

    /// Marks `key` as in-flight if neither cached nor already requested.
    pub fn try_mark_in_flight(&self, key: K) -> bool {
        !self.entries.contains_key(&key) && self.in_flight.borrow_mut().insert(key)
    }

    /// Return the replaced or evicted image so the window can release its GPU texture.
    pub fn insert(&mut self, key: K, image: Option<Arc<RenderImage>>) -> Option<Arc<RenderImage>> {
        self.in_flight.get_mut().remove(&key);
        if let Some(slot) = self.entries.get_mut(&key) {
            return std::mem::replace(slot, image);
        }
        let evicted = if self.entries.len() == self.max_entries {
            let oldest = self
                .order
                .pop_front()
                .expect("full image cache has a first key");
            self.entries.remove(&oldest).flatten()
        } else {
            None
        };
        self.order.push_back(key.clone());
        self.entries.insert(key, image);
        evicted
    }
}

impl Default for SystemIconCache {
    fn default() -> Self {
        Self::new(600)
    }
}

impl SystemIconCache {
    /// A theme change invalidates both cached icons and pending lookups.
    pub fn clear_and_drain_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.order.clear();
        self.in_flight.get_mut().clear();
        self.entries.drain().filter_map(|(_, img)| img).collect()
    }
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self::new(400)
    }
}

impl ThumbnailCache {
    /// Another app can supply a thumbnail without changing the source file.
    /// Retry completed misses on refresh, keeping decoded images and active requests.
    pub fn forget_misses(&mut self) {
        self.entries.retain(|_, image| image.is_some());
        self.order.retain(|key| self.entries.contains_key(key));
    }
}
