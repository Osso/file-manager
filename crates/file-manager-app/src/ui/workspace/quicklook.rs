//! Preview synchronization and QuickLook media controls.

use super::*;

impl Workspace {
    /// Triggers an asynchronous preview load whenever Inspector or QuickLook is visible
    /// (supporting both local filesystem items and virtual archive entries).
    pub(super) fn sync_preview_for_selection(&mut self, cx: &mut Context<Self>) {
        self.sync_video_playback_for_quicklook();

        if !self.settings.show_inspector && !self.quicklook_open {
            return;
        }
        let target = self
            .active_tab()
            .and_then(|t| t.model.active_pane_ref().primary_selected_entry())
            .filter(|e| matches!(e.location, Location::Local(_) | Location::Archive { .. }))
            .map(|e| (e.location.clone(), e.kind));

        let Some((location, kind)) = target else {
            self.preview_location = None;
            self.preview_payload = PreviewPayload::Loading;
            self.pdf_page_cache.clear();
            self.pdf_zoom = 1.0;
            return;
        };

        if self.preview_location.as_ref() == Some(&location)
            && !matches!(self.preview_payload, PreviewPayload::Loading)
        {
            return;
        }

        self.preview_generation = self.preview_generation.wrapping_add(1);
        let generation = self.preview_generation;
        self.preview_location = Some(location.clone());
        self.preview_payload = PreviewPayload::Loading;
        self.pdf_page_cache.clear();
        self.pdf_zoom = 1.0;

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
            let _ = tx.unbounded_send(BgEvent::PreviewReady {
                generation,
                location,
                payload,
            });
        });
        cx.notify();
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

    fn sync_video_playback_for_quicklook(&mut self) {
        if !self.quicklook_open {
            self.stop_video_playback();
            return;
        }
        let target_video = self
            .active_tab()
            .and_then(|t| t.model.active_pane_ref().primary_selected_entry())
            .filter(|e| e.kind == FileKind::Video)
            .and_then(|e| e.location.as_local_path())
            .map(|p| p.to_path_buf());

        let Some(path) = target_video else {
            self.stop_video_playback();
            return;
        };

        if self.video_playback.as_ref().is_some_and(|v| v.path == path) {
            return;
        }

        self.stop_video_playback();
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
            let _ = tx.unbounded_send(BgEvent::VideoNotify { generation, notify });
        }) {
            Ok(handle) => {
                self.video_playback = Some(VideoPlaybackState {
                    generation,
                    path,
                    handle,
                    frame: None,
                    position_secs: 0.0,
                    duration_secs: 0.0,
                    playing: false,
                    muted: initial_muted,
                    volume: initial_vol,
                    native_width: 0,
                    native_height: 0,
                    ready: false,
                    error: None,
                    scrubbing: false,
                    dragging_volume: false,
                    seek_bar_bounds: Rc::new(Cell::new(None)),
                    volume_bar_bounds: Rc::new(Cell::new(None)),
                });
            }
            Err(err) => {
                let _ = err;
            }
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
            video.volume = restored;
            video.muted = false;
            video.handle.set_volume(restored as f64 / 100.0);
            video.handle.set_muted(false);
            self.settings.quicklook_video_volume = restored;
            self.settings.quicklook_video_muted = false;
        } else {
            video.muted = true;
            video.handle.set_muted(true);
            self.settings.quicklook_video_muted = true;
        }
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn video_set_volume_percent(&mut self, percent: u8, persist: bool, cx: &mut Context<Self>) {
        let vol = percent.min(100);
        let muted = vol == 0;
        if let Some(video) = self.video_playback.as_mut() {
            video.volume = vol;
            video.muted = muted;
            video.handle.set_volume(vol as f64 / 100.0);
            video.handle.set_muted(muted);
        }
        self.settings.quicklook_video_muted = muted;
        if vol > 0 {
            self.settings.quicklook_video_volume = vol;
        }
        if persist {
            let _ = self.settings.save();
        }
        cx.notify();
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

    pub fn pdf_goto_page(&mut self, target_page: u32, cx: &mut Context<Self>) {
        let Some(location) = self.preview_location.clone() else {
            return;
        };
        let (page_count, already_showing) = match &self.preview_payload {
            PreviewPayload::Pdf {
                page_index,
                page_count,
                loading_page,
                ..
            } => (
                *page_count,
                *page_index == target_page && loading_page.is_none(),
            ),
            _ => return,
        };
        if page_count == 0 || target_page >= page_count || already_showing {
            return;
        }

        if let Some((cached_img, w, h)) = self.pdf_page_cache.get(&target_page).cloned() {
            self.preview_payload = PreviewPayload::Pdf {
                image: cached_img,
                page_index: target_page,
                page_count,
                page_width: w,
                page_height: h,
                loading_page: None,
            };
            cx.notify();
            return;
        }

        if let PreviewPayload::Pdf {
            ref mut loading_page,
            ..
        } = self.preview_payload
        {
            if *loading_page == Some(target_page) {
                return;
            }
            *loading_page = Some(target_page);
        }
        cx.notify();

        let generation = self.preview_generation;
        let tx = self.bg_tx.clone();
        match location.clone() {
            Location::Local(path) => {
                tokio_runtime().spawn(async move {
                    let result = tokio::task::spawn_blocking(move || {
                        decode_pdf_page_from_path(&path, target_page, PDF_PREVIEW_MAX_DIM)
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("PDF render task failed: {e}")));
                    let _ = tx.unbounded_send(BgEvent::PdfPageReady {
                        generation,
                        location,
                        page_index: target_page,
                        result,
                    });
                });
            }
            Location::Archive {
                archive_path,
                inner_path,
            } => {
                tokio_runtime().spawn(async move {
                    let result = tokio::task::spawn_blocking(move || {
                        let (bytes, truncated) =
                            file_manager_vfs::archive::read_archive_entry_bytes(
                                &archive_path,
                                &inner_path,
                                16 * 1024 * 1024,
                            )?;
                        if truncated {
                            return Err("Archived PDF exceeds 16 MiB inline limit.".to_string());
                        }
                        decode_pdf_page_from_bytes(&bytes, target_page, PDF_PREVIEW_MAX_DIM)
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("PDF render task failed: {e}")));
                    let _ = tx.unbounded_send(BgEvent::PdfPageReady {
                        generation,
                        location,
                        page_index: target_page,
                        result,
                    });
                });
            }
            _ => {}
        }
    }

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

    pub fn toggle_quicklook(&mut self, cx: &mut Context<Self>) {
        if self.quicklook_open {
            self.quicklook_open = false;
            self.stop_video_playback();
            cx.notify();
            return;
        }
        let has_selection = self
            .active_tab()
            .and_then(|t| t.model.active_pane_ref().primary_selected_entry())
            .is_some();
        if has_selection {
            self.quicklook_open = true;
            self.context_menu = None;
            self.sync_preview_for_selection(cx);
            cx.notify();
        }
    }

    pub fn close_quicklook(&mut self, cx: &mut Context<Self>) {
        if self.quicklook_open {
            self.quicklook_open = false;
            self.stop_video_playback();
            cx.notify();
        }
    }
}
