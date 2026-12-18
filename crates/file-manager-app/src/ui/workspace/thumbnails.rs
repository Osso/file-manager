//! Thumbnail and native shell icon caching.

use super::*;

impl Workspace {
    /// Returns the cached content thumbnail of local file `entry` (none for a file without
    /// one), or queues a deduplicated lookup on the shell worker.
    pub fn get_or_request_thumbnail(
        &self,
        entry: &FileEntry,
        size_px: i32,
    ) -> Option<Arc<RenderImage>> {
        let path = entry.location.as_local_path()?;
        let key = ThumbnailKey {
            path: path.to_path_buf(),
            stamp: entry.preview_stamp,
            size_px,
        };
        self.thumbnails.mark_visible(&key);
        if let Some(cached) = self.thumbnails.get(&key) {
            return cached.clone();
        }
        if self.thumbnails.try_mark_in_flight(key.clone()) {
            let request = self.thumbnails.start_request(key.clone());
            let tx = self.bg_tx.clone();
            let path_owned = path.to_path_buf();
            self.shell_worker.request_thumbnail_cancellable(
                path_owned,
                size_px,
                false,
                request,
                move |raw| {
                    let image = raw.and_then(raw_bgra_to_render_image);
                    let _ = tx
                        .unbounded_send(BgEvent::Media(MediaEvent::ThumbnailReady { key, image }));
                },
            );
        }
        None
    }

    /// Completes the rendered frame: queued grid thumbnails that were not visible in it are
    /// cancelled before the next frame's visibility is recorded.
    pub(super) fn finish_thumbnail_frame(&mut self) {
        self.thumbnails.finish_frame();
    }

    /// Returns a cached themed icon for `entry` (respecting `settings.icon_style`)
    /// or queues a deduplicated lookup, returning `None` when File Manager's built-in vector
    /// icon should be rendered (or while the first lookup is in flight).
    pub fn get_or_request_entry_icon(
        &self,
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
                    let _ = tx.unbounded_send(BgEvent::Media(MediaEvent::SystemIconReady {
                        generation,
                        key,
                        image,
                    }));
                });
        }
        None
    }

    /// Invalidates all cached system icons so icon-theme changes appear on refresh without
    /// restart. Content thumbnails stay: they are keyed by the file's preview stamp.
    pub fn invalidate_system_icons(&mut self, cx: &mut Context<Self>) {
        self.system_icon_generation = self.system_icon_generation.wrapping_add(1);
        redetect_system_icon_theme();
        self.stale_gpu_images
            .extend(self.system_icons.clear_and_drain_images());
        cx.notify();
    }
}
