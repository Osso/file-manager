//! Motion for pane items: hover fades, press feedback, and folder entry and exit. None of it
//! delays input; `reduce_motion` turns it off. A view switch is instant.

use super::*;
use gpui_kit::AnyElement;

const HOVER_IN: Duration = Duration::from_millis(70);
const HOVER_OUT: Duration = Duration::from_millis(160);
const PRESS: Duration = Duration::from_millis(110);
const FOLDER: Duration = Duration::from_millis(190);
/// How far a folder's contents slide while fading in: down into a subfolder, up to a parent.
const FOLDER_SLIDE_PX: f32 = 10.;
/// Columns slide sideways instead: in from the right into a subfolder, from the left to a parent.
const COLUMNS_SLIDE_PX: f32 = 28.;

#[derive(Default)]
pub(super) struct PaneMotion {
    hovered: Option<(usize, Instant)>,
    /// The item the pointer left, with the hover amount it had then.
    left: Option<(usize, Instant, f32)>,
    pressed: Option<(usize, Instant)>,
    /// The folder shown last.
    shown: Option<Location>,
    /// When the folder shown last changed, and which way it moved.
    folder: Option<(Instant, f32)>,
}

fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

fn progress(started: Instant, duration: Duration, now: Instant) -> f32 {
    now.duration_since(started)
        .div_duration_f32(duration)
        .min(1.)
}

impl PaneMotion {
    fn hover_amount(&self, idx: usize, now: Instant) -> f32 {
        match (self.hovered, self.left) {
            (Some((i, at)), _) if i == idx => progress(at, HOVER_IN, now),
            (_, Some((i, at, from))) if i == idx => from * (1. - progress(at, HOVER_OUT, now)),
            _ => 0.,
        }
    }

    fn animating(&self, now: Instant) -> bool {
        let busy = |at: Instant, d: Duration| now.duration_since(at) < d;
        self.hovered.is_some_and(|(_, at)| busy(at, HOVER_IN))
            || self.left.is_some_and(|(_, at, _)| busy(at, HOVER_OUT))
            || self.pressed.is_some_and(|(_, at)| busy(at, PRESS))
            || self.folder.is_some_and(|(at, _)| busy(at, FOLDER))
    }

    /// Starts the folder transition from the folder last shown to `shown`.
    fn start_transition(&mut self, shown: Option<Location>, enabled: bool, now: Instant) {
        (self.hovered, self.left, self.pressed) = (None, None, None);
        self.folder = None;
        let old = std::mem::replace(&mut self.shown, shown);
        if let (Some(old), Some(new)) = (old, &self.shown)
            && enabled
        {
            self.folder = Some((now, folder_direction(&old, new)));
        }
    }
}

/// +1 into a subfolder, -1 out to a parent, 0 elsewhere.
fn folder_direction(from: &Location, to: &Location) -> f32 {
    match (from.as_local_path(), to.as_local_path()) {
        (Some(a), Some(b)) if b.starts_with(a) => 1.,
        (Some(a), Some(b)) if a.starts_with(b) => -1.,
        _ => 0.,
    }
}

impl Workspace {
    pub(crate) fn motion_enabled(&self, cx: &App) -> bool {
        !self.settings.reduce_motion && !cx.reduce_motion()
    }

    /// Notices a new folder before the pane is built, and keeps frames coming while anything
    /// moves.
    pub(super) fn begin_pane_motion(&mut self, window: &mut Window, cx: &App) {
        let now = Instant::now();
        let shown = self.active_tab().map(|tab| tab.model.pane.location.clone());
        let loading = self.pane_loading();
        let enabled = self.motion_enabled(cx);
        let motion = &mut self.pane_motion;
        if shown != motion.shown {
            motion.start_transition(shown, enabled, now);
        }
        // A folder fades in once its listing arrives; loading ends with a repaint of its own.
        if loading && let Some((at, _)) = &mut motion.folder {
            *at = now;
        } else if motion.animating(now) {
            window.request_animation_frame();
        }
    }

    pub(crate) fn set_item_hovered(&mut self, idx: usize, hovered: bool) {
        let now = Instant::now();
        let motion = &mut self.pane_motion;
        let leaving = match motion.hovered {
            Some((old, _)) if (old == idx) != hovered => Some(old),
            _ => None,
        };
        if let Some(old) = leaving {
            motion.left = Some((old, now, motion.hover_amount(old, now)));
            motion.hovered = None;
        }
        if hovered && motion.hovered.is_none() {
            motion.hovered = Some((idx, now));
        }
    }

    pub(crate) fn press_item(&mut self, idx: usize) {
        self.pane_motion.pressed = Some((idx, Instant::now()));
    }

    /// How far the hover highlight of item `idx` has faded in, 0 to 1.
    pub(crate) fn item_hover_amount(&self, idx: usize, cx: &App) -> f32 {
        if !self.motion_enabled(cx) {
            let hovered = self.pane_motion.hovered.is_some_and(|(i, _)| i == idx);
            return if hovered { 1. } else { 0. };
        }
        self.pane_motion.hover_amount(idx, Instant::now())
    }

    /// The press flash of item `idx`, 1 at the click and 0 after 110 ms.
    pub(crate) fn item_press_amount(&self, idx: usize, cx: &App) -> f32 {
        match self.pane_motion.pressed {
            Some((i, at)) if i == idx && self.motion_enabled(cx) => {
                1. - progress(at, PRESS, Instant::now())
            }
            _ => 0.,
        }
    }

    fn pane_loading(&self) -> bool {
        self.active_tab().is_some_and(|tab| tab.model.pane.loading)
    }

    /// The pane body of an item view, fading and sliding in after a folder change: sideways
    /// in Columns, vertically otherwise. The wrapper stays when nothing moves, so the tree is
    /// stable.
    pub(crate) fn animate_pane_body(&self, mode: ViewMode, body: AnyElement) -> AnyElement {
        let folder = self.pane_motion.folder.filter(|_| !self.pane_loading());
        let (opacity, slide) = if let Some((at, direction)) = folder {
            let t = ease_out(progress(at, FOLDER, Instant::now()));
            (t, direction * (1. - t))
        } else {
            (1., 0.)
        };
        let (left, top) = if mode == ViewMode::Columns {
            (slide * COLUMNS_SLIDE_PX, 0.)
        } else {
            (0., slide * FOLDER_SLIDE_PX)
        };
        div()
            .relative()
            .size_full()
            .left(px(left))
            .top(px(top))
            .opacity(opacity)
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    #[test]
    fn hover_fades_in_and_reverses_from_the_reached_amount() {
        let start = Instant::now();
        let mut motion = PaneMotion {
            hovered: Some((3, start)),
            ..Default::default()
        };
        assert_eq!(motion.hover_amount(3, start), 0.);
        assert_eq!(motion.hover_amount(3, ms(start, 70)), 1.);
        let half = motion.hover_amount(3, ms(start, 35));
        assert!((half - 0.5).abs() < 0.01, "{half}");
        // Leaving half way fades out from 0.5, over 160 ms, without a jump.
        motion.hovered = None;
        motion.left = Some((3, ms(start, 35), half));
        assert_eq!(motion.hover_amount(3, ms(start, 35)), half);
        let later = motion.hover_amount(3, ms(start, 115));
        assert!((later - half / 2.).abs() < 0.01, "{later}");
        assert_eq!(motion.hover_amount(3, ms(start, 195)), 0.);
        assert!(motion.animating(ms(start, 194)));
        assert!(!motion.animating(ms(start, 195)));
    }

    #[test]
    fn folder_direction_follows_the_path() {
        let at = |p: &str| Location::local(p);
        assert_eq!(folder_direction(&at("/a"), &at("/a/b")), 1.);
        assert_eq!(folder_direction(&at("/a/b"), &at("/a")), -1.);
        assert_eq!(folder_direction(&at("/a/b"), &at("/a/c")), 0.);
    }

    #[test]
    fn folder_change_slides_and_reduced_motion_starts_nothing() {
        let start = Instant::now();
        let mut motion = PaneMotion {
            shown: Some(Location::local("/a")),
            ..Default::default()
        };
        motion.start_transition(Some(Location::local("/a/b")), true, start);
        assert_eq!(motion.folder.map(|(_, d)| d), Some(1.));
        let mut still = PaneMotion {
            shown: Some(Location::local("/a")),
            ..Default::default()
        };
        still.start_transition(Some(Location::local("/a/b")), false, start);
        assert!(still.folder.is_none() && !still.animating(start));
    }
}
