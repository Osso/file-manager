//! Motion for pane items: hover fades, press feedback, folder entry and exit, and the
//! Details / Grid / Compact morph. None of it delays input; `reduce_motion` turns it off.

use super::*;
use gpui_kit::{AnyElement, ObjectFit, img};

const HOVER_IN: Duration = Duration::from_millis(70);
const HOVER_OUT: Duration = Duration::from_millis(160);
const PRESS: Duration = Duration::from_millis(110);
const FOLDER: Duration = Duration::from_millis(190);
const MORPH: Duration = Duration::from_millis(340);
/// How far a folder's contents slide while fading in: down into a subfolder, up to a parent.
const FOLDER_SLIDE_PX: f32 = 10.;

#[derive(Default)]
pub(super) struct PaneMotion {
    hovered: Option<(usize, Instant)>,
    /// The item the pointer left, with the hover amount it had then.
    left: Option<(usize, Instant, f32)>,
    pressed: Option<(usize, Instant)>,
    shown: Option<(Location, ViewMode)>,
    /// When the folder shown last changed, and which way it moved.
    folder: Option<(Instant, f32)>,
    morph: Option<Morph>,
    /// Items drawn in the frame being built, and in the frame before it.
    drawn: RefCell<Vec<ItemShape>>,
    previous: Vec<ItemShape>,
}

/// Where an item was drawn and what it showed.
#[derive(Clone)]
pub(crate) struct ItemShape {
    pub location: Location,
    pub bounds: Bounds<Pixels>,
    pub kind: FileKind,
    pub name: SharedString,
    pub image: Option<Arc<RenderImage>>,
}

/// A view switch: items move from their shapes in the old view to those in the new one.
struct Morph {
    started: Instant,
    from: Vec<ItemShape>,
    /// Filled once the new view has been drawn.
    to: Vec<ItemShape>,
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
            || self.morph.is_some()
            || self.folder.is_some_and(|(at, _)| busy(at, FOLDER))
    }

    /// Moves last frame's item shapes to `previous` and ends a finished morph.
    fn advance_frame(&mut self, now: Instant) {
        self.previous = self.drawn.take();
        if let Some(morph) = &mut self.morph {
            if morph.to.is_empty() {
                morph.to = self.previous.clone();
            }
            if now.duration_since(morph.started) >= MORPH {
                self.morph = None;
            }
        }
    }

    /// Starts the folder or view transition from the pane last shown to `shown`.
    fn start_transition(
        &mut self,
        shown: Option<(Location, ViewMode)>,
        enabled: bool,
        now: Instant,
    ) {
        (self.hovered, self.left, self.pressed) = (None, None, None);
        (self.morph, self.folder) = (None, None);
        let old = std::mem::replace(&mut self.shown, shown);
        let (Some((old_loc, old_mode)), Some((loc, mode))) = (old, &self.shown) else {
            return;
        };
        if !enabled || !is_item_view(*mode) {
            return;
        }
        if old_loc != *loc {
            self.folder = Some((now, folder_direction(&old_loc, loc)));
        } else if is_item_view(old_mode) {
            let from = std::mem::take(&mut self.previous);
            self.morph = Some(Morph {
                started: now,
                from,
                to: Vec::new(),
            });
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

fn is_item_view(mode: ViewMode) -> bool {
    matches!(mode, ViewMode::Details | ViewMode::Grid | ViewMode::Compact)
}

impl Workspace {
    pub(crate) fn motion_enabled(&self, cx: &App) -> bool {
        !self.settings.reduce_motion && !cx.reduce_motion()
    }

    /// Notices a new folder or view before the pane is built, and keeps frames coming while
    /// anything moves.
    pub(super) fn begin_pane_motion(&mut self, window: &mut Window, cx: &App) {
        let now = Instant::now();
        let shown = self.active_tab().map(|tab| {
            let pane = &tab.model.pane;
            (
                pane.location.clone(),
                pane.view_mode.for_location(&pane.location),
            )
        });
        let loading = self.pane_loading();
        let enabled = self.motion_enabled(cx);
        let motion = &mut self.pane_motion;
        motion.advance_frame(now);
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

    pub(crate) fn record_item_shape(&self, shape: ItemShape) {
        self.pane_motion.drawn.borrow_mut().push(shape);
    }

    /// The pane body of an item view: fading and sliding in after a folder change, or
    /// fading in under a morph. The wrapper stays when nothing moves, so the tree is stable.
    pub(crate) fn animate_pane_body(&self, body: AnyElement) -> AnyElement {
        let now = Instant::now();
        let motion = &self.pane_motion;
        let (opacity, slide) = if let Some(morph) = &motion.morph {
            let t = progress(morph.started, MORPH, now);
            (((t - 0.35) / 0.65).clamp(0., 1.), 0.)
        } else if let Some((at, direction)) = motion.folder.filter(|_| !self.pane_loading()) {
            let t = ease_out(progress(at, FOLDER, now));
            (t, direction * FOLDER_SLIDE_PX * (1. - t))
        } else {
            (1., 0.)
        };
        div()
            .relative()
            .size_full()
            .top(px(slide))
            .opacity(opacity)
            .child(body)
            .into_any_element()
    }

    /// The items moving between their old and new view shapes.
    pub(super) fn render_morph(&self) -> Option<AnyElement> {
        let morph = self.pane_motion.morph.as_ref()?;
        let t = ease_out(progress(morph.started, MORPH, Instant::now()));
        let opacity = 1. - ((t - 0.7) / 0.3).clamp(0., 1.);
        let p = self.palette();
        let ghosts = morph.from.iter().filter_map(|from| {
            let to = morph.to.iter().find(|to| to.location == from.location);
            // Before the new view is drawn, items wait where they were.
            let target = match to {
                Some(to) => to.bounds,
                None if morph.to.is_empty() => from.bounds,
                None => return None,
            };
            Some(render_ghost(from, lerp_bounds(from.bounds, target, t), p))
        });
        let layer = div().absolute().inset_0().opacity(opacity).children(ghosts);
        Some(layer.into_any_element())
    }
}

fn lerp_bounds(a: Bounds<Pixels>, b: Bounds<Pixels>, t: f32) -> Bounds<Pixels> {
    let mix = |x: Pixels, y: Pixels| x + (y - x) * t;
    Bounds::new(
        gpui_kit::point(mix(a.origin.x, b.origin.x), mix(a.origin.y, b.origin.y)),
        gpui_kit::size(
            mix(a.size.width, b.size.width),
            mix(a.size.height, b.size.height),
        ),
    )
}

fn render_ghost(item: &ItemShape, bounds: Bounds<Pixels>, p: Palette) -> AnyElement {
    // A tile keeps its name under the image; a row puts it beside the icon.
    let tall = bounds.size.height > px(48.);
    let label_h = if tall { px(22.) } else { px(8.) };
    let icon_px = (bounds.size.height - label_h)
        .min(bounds.size.width)
        .max(px(16.));
    div()
        .absolute()
        .left(bounds.origin.x)
        .top(bounds.origin.y)
        .w(bounds.size.width)
        .h(bounds.size.height)
        .flex()
        .map(|el| {
            if tall {
                el.flex_col().justify_center()
            } else {
                el.pl_2()
            }
        })
        .items_center()
        .gap_1()
        .overflow_hidden()
        .child(div().flex_shrink_0().child(ghost_visual(item, icon_px, p)))
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_primary))
                .whitespace_nowrap()
                .child(item.name.clone()),
        )
        .into_any_element()
}

/// The thumbnail or kind icon of a moving item, `icon_px` square.
fn ghost_visual(item: &ItemShape, icon_px: Pixels, p: Palette) -> AnyElement {
    match &item.image {
        Some(image) => img(image.clone())
            .w(icon_px)
            .h(icon_px)
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        None => {
            let (icon, hex) = crate::theme::file_kind_visual(item.kind, p);
            gpui_kit::component::Icon::new(icon)
                .size(icon_px)
                .text_color(solid(hex))
                .into_any_element()
        }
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
    fn view_switch_morphs_but_folder_change_slides() {
        let start = Instant::now();
        let grid = (Location::local("/a"), ViewMode::Grid);
        let mut motion = PaneMotion {
            shown: Some(grid.clone()),
            ..Default::default()
        };
        motion.start_transition(Some((grid.0.clone(), ViewMode::Details)), true, start);
        assert!(motion.morph.is_some() && motion.folder.is_none());
        motion.start_transition(
            Some((Location::local("/a/b"), ViewMode::Details)),
            true,
            start,
        );
        assert!(motion.morph.is_none());
        assert_eq!(motion.folder.map(|(_, d)| d), Some(1.));
        // Reduced motion starts nothing.
        let mut still = PaneMotion {
            shown: Some(grid.clone()),
            ..Default::default()
        };
        still.start_transition(Some((grid.0, ViewMode::Details)), false, start);
        assert!(still.morph.is_none() && !still.animating(start));
    }
}
