//! Thumbnail and native shell icon caching.

use super::*;

impl Workspace {
    /// Returns a cached native Shell thumbnail or queues a deduplicated COM STA lookup.
    pub fn get_or_request_thumbnail(
        &mut self,
        path: &Path,
        modified_secs: i64,
        size_px: i32,
        icon_fallback: bool,
    ) -> Option<Arc<RenderImage>> {
        let key = ThumbnailKey {
            path: path.to_path_buf(),
            modified_secs,
            size_px,
            icon_fallback,
        };
        if let Some(cached) = self.thumbnails.get(&key) {
            return cached.clone();
        }
        if self.thumbnails.try_mark_in_flight(key.clone()) {
            let tx = self.bg_tx.clone();
            let generation = self.system_icon_generation;
            let path_owned = path.to_path_buf();
            self.shell_worker
                .request_thumbnail(path_owned, size_px, icon_fallback, move |raw| {
                    let image = raw.and_then(raw_bgra_to_render_image);
                    let _ = tx.unbounded_send(BgEvent::ThumbnailReady {
                        generation,
                        key,
                        image,
                    });
                });
        }
        None
    }

    /// Returns a cached native Windows system icon for `entry` (respecting `settings.icon_style`)
    /// or queues a deduplicated COM STA lookup, returning `None` when File Manager's built-in vector
    /// icon should be rendered (or while the first lookup is in flight).
    pub fn get_or_request_entry_icon(
        &mut self,
        entry: &FileEntry,
        size_px: i32,
    ) -> Option<Arc<RenderImage>> {
        let (key, req) = resolve_system_icon_target(entry, self.settings.icon_style, size_px)?;
        if let Some(cached) = self.system_icons.get(&key) {
            return cached.clone();
        }
        if self.system_icons.try_mark_in_flight(key.clone()) {
            let tx = self.bg_tx.clone();
            let generation = self.system_icon_generation;
            self.shell_worker
                .request_system_icon(req, size_px, move |raw| {
                    let image = raw.and_then(raw_bgra_to_render_image);
                    let _ = tx.unbounded_send(BgEvent::SystemIconReady {
                        generation,
                        key,
                        image,
                    });
                });
        }
        None
    }

    /// Invalidates all cached Windows system icons (and icon-fallback Grid thumbnails) and
    /// refreshes the process Shell icon list so default-app association changes (e.g.
    /// "Open With -> Always") appear live without restart.
    pub fn invalidate_system_icons(&mut self, cx: &mut Context<Self>) {
        self.system_icon_generation = self.system_icon_generation.wrapping_add(1);
        self.stale_gpu_images
            .extend(self.system_icons.clear_and_drain_images());
        self.stale_gpu_images
            .extend(self.thumbnails.clear_icon_fallbacks_and_drain_images());
        self.shell_worker.refresh_icon_cache();
        cx.notify();
    }
}
