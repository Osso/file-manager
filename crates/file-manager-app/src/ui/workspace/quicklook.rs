//! Preview synchronization and QuickLook media controls.

use super::*;

impl Workspace {
    pub(super) fn preview_selection(&self) -> Option<&FileEntry> {
        self.active_tab()
            .and_then(|tab| tab.model.pane.primary_selected_entry())
    }

    /// Triggers an asynchronous preview load while QuickLook is open
    /// (supporting both local filesystem items and virtual archive entries).
    pub(super) fn sync_preview_for_selection(&mut self, cx: &mut Context<Self>) {
        // Quick Look shows the selected item and opens only on one: with nothing selected (a
        // folder left, the item deleted) it closes, instead of taking the keys unseen.
        if self.preview_selection().is_none() {
            self.close_quicklook(cx);
        }
        self.sync_video_playback_for_quicklook(cx);

        if !self.quicklook_open {
            return;
        }
        let target = self
            .preview_selection()
            .filter(|e| matches!(e.location, Location::Local(_) | Location::Archive { .. }))
            .map(|e| (e.location.clone(), e.kind, e.preview_stamp));

        let Some((location, kind, stamp)) = target else {
            // A load still running for the item before must not show up here.
            self.preview_generation = self.preview_generation.wrapping_add(1);
            self.preview_location = None;
            self.replace_preview_payload(PreviewPayload::Loading);
            self.clear_pdf_page_cache();
            self.pdf_zoom = 1.0;
            return;
        };

        // A read error can clear after chmod, even with the same time and size.
        if self.preview_location.as_ref() == Some(&location)
            && self.preview_stamp == stamp
            && !matches!(self.preview_payload, PreviewPayload::ReadError { .. })
        {
            return;
        }
        self.preview_stamp = stamp;

        self.preview_generation = self.preview_generation.wrapping_add(1);
        let generation = self.preview_generation;
        self.preview_location = Some(location.clone());
        self.replace_preview_payload(PreviewPayload::Loading);
        self.clear_pdf_page_cache();
        self.pdf_zoom = 1.0;
        self.quicklook_scroll.set_offset(gpui_kit::Point::default());

        let worker = self.shell_worker.clone();
        let palette = self.palette();
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let loc_clone = location.clone();
            let payload = tokio::task::spawn_blocking(move || match loc_clone {
                Location::Local(path) => load_preview_blocking(path, kind, worker, palette),
                Location::Archive {
                    archive_path,
                    inner_path,
                } => load_archive_entry_preview_blocking(archive_path, inner_path, kind, palette),
                _ => PreviewPayload::Unsupported {
                    reason: "Preview is not available for this location.".to_string(),
                },
            })
            .await
            .unwrap_or_else(|_| PreviewPayload::Unsupported {
                reason: "Preview worker failed.".to_string(),
            });
            let _ = tx.unbounded_send(BgEvent::Media(MediaEvent::PreviewReady {
                generation,
                location,
                payload,
            }));
        });
        cx.notify();
    }

    /// Shows `payload`, releasing the GPU texture of the image it replaces.
    pub(super) fn replace_preview_payload(&mut self, payload: PreviewPayload) {
        let old = std::mem::replace(&mut self.preview_payload, payload);
        if let Some(image) = old.image()
            && !self
                .preview_payload
                .image()
                .is_some_and(|new| Arc::ptr_eq(new, image))
        {
            self.stale_gpu_images.push(image.clone());
        }
    }

    /// Forgets the rendered PDF pages, releasing their GPU textures.
    pub(super) fn clear_pdf_page_cache(&mut self) {
        self.stale_gpu_images
            .extend(self.pdf_page_cache.drain().map(|(_, (image, _, _))| image));
    }

    pub(super) fn stop_video_playback(&mut self) {
        self.video_generation = self.video_generation.wrapping_add(1);
        if let Some(mut video) = self.video_playback.take() {
            video.handle.stop();
            if let Some(frame) = video.frame.take() {
                self.stale_gpu_images.push(frame);
            }
        }
    }

    fn sync_video_playback_for_quicklook(&mut self, cx: &mut Context<Self>) {
        if !self.quicklook_open {
            self.stop_video_playback();
            return;
        }
        let target_video = self
            .preview_selection()
            .filter(|e| e.kind == FileKind::Video)
            .and_then(|e| Some((e.location.as_local_path()?.to_path_buf(), e.preview_stamp)));

        let Some((path, stamp)) = target_video else {
            self.stop_video_playback();
            return;
        };

        // A video replaced on disk starts again from the new file.
        if self
            .video_playback
            .as_ref()
            .is_some_and(|v| v.path == path && v.stamp == stamp)
        {
            return;
        }

        self.stop_video_playback();
        self.start_video_playback(path, stamp, cx);
    }

    /// Plays the video at `path` (`stamp`: its preview stamp) in QuickLook, with the volume
    /// and mute from the settings.
    fn start_video_playback(&mut self, path: PathBuf, stamp: PreviewStamp, cx: &mut Context<Self>) {
        let generation = self.video_generation;
        let initial_vol = self.settings.quicklook_video_volume.min(100);
        let initial_muted = self.settings.quicklook_video_muted || initial_vol == 0;
        let options = VideoStartOptions {
            initial_muted,
            initial_volume: initial_vol as f64 / 100.0,
            loop_playback: true,
        };
        let tx = self.bg_tx.clone();
        match spawn_video_player(path.clone(), options, move |notify| {
            let _ = tx.unbounded_send(BgEvent::Media(MediaEvent::VideoNotify {
                generation,
                notify,
            }));
        }) {
            Ok(handle) => {
                self.video_playback = Some(VideoPlaybackState {
                    muted: initial_muted,
                    volume: initial_vol,
                    ..VideoPlaybackState::new(generation, path, stamp, handle)
                });
            }
            Err(err) => self.show_toast(err.to_string(), ToastKind::Error, cx),
        }
    }

    pub fn video_toggle_play(&mut self, cx: &mut Context<Self>) {
        if let Some(video) = self.video_playback.as_mut() {
            video.handle.toggle_play();
            cx.notify();
        }
    }

    pub fn video_toggle_mute(&mut self, cx: &mut Context<Self>) {
        let Some(video) = self.video_playback.as_mut() else {
            return;
        };
        if video.muted {
            let restored = if video.volume > 0 {
                video.volume.min(100)
            } else if self.settings.quicklook_video_volume > 0 {
                self.settings.quicklook_video_volume.min(100)
            } else {
                70
            };
            Self::apply_video_audio(video, restored, false);
            self.settings.quicklook_video_volume = restored;
            self.settings.quicklook_video_muted = false;
        } else {
            video.muted = true;
            video.handle.set_muted(true);
            self.settings.quicklook_video_muted = true;
        }
        self.save_settings(cx);
        cx.notify();
    }

    pub fn video_set_volume_percent(&mut self, percent: u8, persist: bool, cx: &mut Context<Self>) {
        let vol = percent.min(100);
        let muted = vol == 0;
        if let Some(video) = self.video_playback.as_mut() {
            Self::apply_video_audio(video, vol, muted);
        }
        self.settings.quicklook_video_muted = muted;
        if vol > 0 {
            self.settings.quicklook_video_volume = vol;
        }
        if persist {
            self.save_settings(cx);
        }
        cx.notify();
    }

    /// Assigns `volume` (percent) and `muted` to the playback state and its handle.
    fn apply_video_audio(video: &mut VideoPlaybackState, volume: u8, muted: bool) {
        video.volume = volume;
        video.muted = muted;
        video.handle.set_volume(volume as f64 / 100.0);
        video.handle.set_muted(muted);
    }

    /// Restores the active player's volume and mute from the settings, without
    /// saving, seeking, or reopening the video. Used to revert to the last
    /// committed snapshot after a failed preference save.
    pub(super) fn restore_video_audio(&mut self) {
        let volume = self.settings.quicklook_video_volume.min(100);
        let muted = self.settings.quicklook_video_muted || volume == 0;
        if let Some(video) = self.video_playback.as_mut() {
            Self::apply_video_audio(video, volume, muted);
        }
    }

    pub fn video_set_volume_from_position(
        &mut self,
        mouse_x: Pixels,
        start_drag: bool,
        cx: &mut Context<Self>,
    ) {
        let bounds = {
            let Some(video) = self.video_playback.as_mut() else {
                return;
            };
            if start_drag {
                video.dragging_volume = true;
            }
            video.volume_bar_bounds.get()
        };
        let Some(bounds) = bounds else {
            return;
        };
        let width: f32 = bounds.size.width.into();
        if width <= 1.0 {
            return;
        }
        let left: f32 = bounds.origin.x.into();
        let curr: f32 = mouse_x.into();
        let frac = ((curr - left) / width).clamp(0.0, 1.0);
        let percent = (frac * 100.0).round() as u8;
        self.video_set_volume_percent(percent, false, cx);
    }

    /// Volume change in percent for one `+` / `-` key press or one scroll notch.
    pub const VIDEO_VOLUME_STEP: i16 = 5;

    pub fn video_adjust_volume_step(&mut self, delta: i16, cx: &mut Context<Self>) {
        let Some(video) = self.video_playback.as_ref() else {
            return;
        };
        let effective = if video.muted {
            0
        } else {
            video.volume.min(100)
        };
        let next = (effective as i16 + delta).clamp(0, 100) as u8;
        self.video_set_volume_percent(next, true, cx);
    }

    pub fn video_seek_relative(&mut self, delta_secs: f64, cx: &mut Context<Self>) {
        if let Some(video) = self.video_playback.as_mut() {
            let max_t = video.duration_secs.max(0.0);
            let next = if max_t > 0.0 {
                (video.position_secs + delta_secs).clamp(0.0, max_t)
            } else {
                (video.position_secs + delta_secs).max(0.0)
            };
            video.position_secs = next;
            video.handle.seek(next);
            cx.notify();
        }
    }

    pub fn video_seek_to_position(
        &mut self,
        mouse_x: Pixels,
        start_scrub: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(video) = self.video_playback.as_mut() {
            if start_scrub {
                video.scrubbing = true;
            }
            let Some(bounds) = video.seek_bar_bounds.get() else {
                return;
            };
            let width: f32 = bounds.size.width.into();
            if width <= 1.0 || video.duration_secs <= 0.0 {
                return;
            }
            let left: f32 = bounds.origin.x.into();
            let curr: f32 = mouse_x.into();
            let frac = ((curr - left) / width).clamp(0.0, 1.0) as f64;
            let target = frac * video.duration_secs;
            video.position_secs = target;
            video.handle.seek(target);
            cx.notify();
        }
    }

    pub fn pdf_step_page(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Some((current, page_count)) = (match &self.preview_payload {
            PreviewPayload::Pdf {
                page_index,
                page_count,
                loading_page,
                ..
            } => Some((loading_page.unwrap_or(*page_index), *page_count)),
            _ => None,
        }) else {
            return;
        };
        if page_count <= 1 {
            return;
        }
        let target = if delta >= 0 {
            current.saturating_add(delta as u32).min(page_count - 1)
        } else {
            current.saturating_sub(delta.unsigned_abs())
        };
        self.pdf_goto_page(target, cx);
    }

    /// The page count of the previewed PDF when `target_page` is one of its pages and not
    /// the page already shown.
    fn pdf_page_count_for_move(&self, target_page: u32) -> Option<u32> {
        let PreviewPayload::Pdf {
            page_index,
            page_count,
            loading_page,
            ..
        } = &self.preview_payload
        else {
            return None;
        };
        let already_showing = *page_index == target_page && loading_page.is_none();
        (target_page < *page_count && !already_showing).then_some(*page_count)
    }

    pub fn pdf_goto_page(&mut self, target_page: u32, cx: &mut Context<Self>) {
        let Some(location) = self.preview_location.clone() else {
            return;
        };
        let Some(page_count) = self.pdf_page_count_for_move(target_page) else {
            return;
        };

        if let Some((cached_img, w, h)) = self.pdf_page_cache.get(&target_page).cloned() {
            self.replace_preview_payload(PreviewPayload::Pdf {
                image: cached_img,
                page_index: target_page,
                page_count,
                page_width: w,
                page_height: h,
                loading_page: None,
            });
            cx.notify();
            return;
        }

        if let Some(loading) = self.loading_pdf_page() {
            if *loading == Some(target_page) {
                return;
            }
            *loading = Some(target_page);
        }
        cx.notify();
        self.spawn_pdf_page_render(location, target_page);
    }

    /// Renders page `target_page` of the PDF at `location` off the UI thread; it arrives as
    /// `PdfPageReady`.
    fn spawn_pdf_page_render(&self, location: Location, target_page: u32) {
        let generation = self.preview_generation;
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let page_location = location.clone();
            let result = tokio::task::spawn_blocking(move || {
                decode_pdf_page_at(&page_location, target_page)
            })
            .await
            .unwrap_or_else(|e| Err(format!("PDF render task failed: {e}")));
            let _ = tx.unbounded_send(BgEvent::Media(MediaEvent::PdfPageReady {
                generation,
                location,
                page_index: target_page,
                result,
            }));
        });
    }

    /// Zoom change per `+` / `−` press or button click.
    pub const PDF_ZOOM_STEP: f32 = 0.25;

    pub fn pdf_set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let clamped = zoom.clamp(1.0, 2.0);
        if (self.pdf_zoom - clamped).abs() > 0.001 {
            self.pdf_zoom = clamped;
            cx.notify();
        }
    }

    pub fn pdf_adjust_zoom(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.pdf_set_zoom(self.pdf_zoom + delta, cx);
    }

    /// Editing a child can change the byte count without changing its folder's timestamp.
    pub(super) fn invalidate_folder_summary(&mut self) {
        if self
            .preview_selection()
            .is_some_and(|entry| entry.is_dir() && entry.location.as_local_path().is_some())
        {
            self.preview_location = None;
        }
    }

    pub fn toggle_quicklook(&mut self, cx: &mut Context<Self>) {
        if self.quicklook_open {
            return self.close_quicklook(cx);
        }
        if self.preview_selection().is_some() {
            self.pending_open_with = None;
            self.quicklook_open = true;
            self.start_quicklook_motion(cx);
            self.context_menu = None;
            self.invalidate_folder_summary();
            // A password may have been supplied elsewhere since the last attempt.
            if matches!(self.preview_payload, PreviewPayload::ArchivePassword { .. }) {
                self.preview_location = None;
            }
            self.sync_preview_for_selection(cx);
            cx.notify();
        }
    }

    pub fn close_quicklook(&mut self, cx: &mut Context<Self>) {
        if self.quicklook_open {
            self.quicklook_open = false;
            self.start_quicklook_motion(cx);
            self.stop_video_playback();
            cx.notify();
        }
    }
}
