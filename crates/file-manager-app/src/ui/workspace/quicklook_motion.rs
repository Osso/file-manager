//! Move the selected Grid thumbnail independently of preview loading and keyboard focus.
use super::*;
use gpui_kit::{ObjectFit, img};

const DURATION: Duration = Duration::from_millis(240);

#[derive(Default)]
pub(super) struct QuickLookMotion {
    thumbnail: RefCell<Option<Thumbnail>>,
    flight: Option<Flight>,
}

struct Thumbnail {
    location: Location,
    bounds: Bounds<Pixels>,
    image: Arc<RenderImage>,
}

struct Flight {
    source: Thumbnail,
    started: Instant,
    opening: bool,
}

impl Flight {
    fn progress(&self, now: Instant) -> f32 {
        let elapsed = now
            .duration_since(self.started)
            .div_duration_f32(DURATION)
            .min(1.0);
        if self.opening { elapsed } else { 1.0 - elapsed }
    }
}

impl Workspace {
    pub(crate) fn record_thumbnail(
        &self,
        location: &Location,
        bounds: Bounds<Pixels>,
        image: &Arc<RenderImage>,
    ) {
        if self
            .preview_selection()
            .is_some_and(|e| &e.location == location)
        {
            self.quicklook_motion.thumbnail.replace(Some(Thumbnail {
                location: location.clone(),
                bounds,
                image: image.clone(),
            }));
        }
    }

    pub(super) fn start_quicklook_motion(&mut self, cx: &App) {
        let previous = self.quicklook_motion.flight.take();
        if self.settings.reduce_motion || cx.reduce_motion() {
            return;
        }
        let Some(entry) = self.preview_selection() else {
            return;
        };
        let now = Instant::now();
        let opening = self.quicklook_open;
        let flight = match previous {
            Some(f) if f.source.location == entry.location => {
                let remaining = DURATION.saturating_sub(now.duration_since(f.started));
                Flight {
                    started: now - remaining,
                    opening,
                    source: f.source,
                }
            }
            _ => {
                let Some(source) = self.quicklook_motion.thumbnail.take() else {
                    return;
                };
                if source.location != entry.location {
                    return;
                }
                Flight {
                    started: now,
                    opening,
                    source,
                }
            }
        };
        self.quicklook_motion.flight = Some(flight);
    }

    pub(super) fn quicklook_frame(&mut self, window: &Window, cx: &App) -> Option<MotionFrame> {
        self.quicklook_motion.thumbnail.take();
        let flight = self.quicklook_motion.flight.as_ref()?;
        let now = Instant::now();
        let selection = self.preview_selection().map(|e| &e.location);
        if self.settings.reduce_motion
            || cx.reduce_motion()
            || flight.opening != self.quicklook_open
            || selection != Some(&flight.source.location)
            || now.duration_since(flight.started) >= DURATION
        {
            self.quicklook_motion.flight = None;
            return None;
        }
        window.request_animation_frame();
        let size = window.viewport_size();
        let progress = flight.progress(now);
        let eased = 1.0 - (1.0 - progress).powi(3);
        let bounds = flight.source.bounds;
        let (w, h) = crate::ui::quicklook::CARD_SIZE;
        let width = bounds.size.width + (px(w) - bounds.size.width) * eased;
        let height = bounds.size.height + (px(h) - bounds.size.height) * eased;
        let center = bounds.center();
        let left = center.x + (size.width / 2.0 - center.x) * eased - width / 2.0;
        let top = center.y + (size.height / 2.0 - center.y) * eased - height / 2.0;
        let opacity = ((progress - 0.6) / 0.4).clamp(0., 1.);
        let visual = div()
            .absolute()
            .left(left)
            .top(top)
            .w(width)
            .h(height)
            .bg(solid(self.palette().bg_surface))
            .opacity(1.0 - opacity)
            .child(
                img(flight.source.image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        Some(MotionFrame { visual, opacity })
    }
}

pub(super) struct MotionFrame {
    pub visual: gpui_kit::Div,
    pub opacity: f32,
}
