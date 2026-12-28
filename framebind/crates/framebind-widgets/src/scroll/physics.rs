//! The scroll physics: the content's motion as a state machine without signals. The view feeds it
//! events, frames and the host's fling reports.

use framebind_core::{FlingConfig, FlingCurve, FlingSample, ScrollStep, SpringConfig};

use super::decay::{decay_duration_ms, decay_offset, decay_time_at};
use super::finite;
use super::glide::Glide;
use super::phase::ScrollPhase;
use super::spline::{fling_extent, spline, spline_time_at};
use crate::settle::{RestFrame, spring_toward, valid_scale};

/// As a share of the viewport.
const MAX_OVERSCROLL: f32 = 0.25;
/// The share of the finger's move that the content follows just past an edge.
const RESISTANCE: f32 = 0.55;
/// Brings the content back to an edge.
const BOUNCE: SpringConfig = SpringConfig::SNAPPY;
/// How much of a page stays in view on the next one, in dp.
const PAGE_OVERLAP: f32 = 48.0;
/// Compose's default `spring()`, which `ScrollState.animateScrollTo` uses.
const ANIMATED_SCROLL: SpringConfig = SpringConfig::new(1_500.0, 1.0);
/// The most viewports that an animated scroll moves through. It jumps the rest, so a long list does
/// not build every row on the way.
pub(super) const MAX_ANIMATED_VIEWPORTS: u32 = 3;

/// The speed in dp/s at which a decay ends. It then has less than half a dp left to go.
pub(super) const DECAY_STOP_SPEED: f32 = 0.5;

/// The curve of a fling that the framework runs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Curve {
    /// Android's `OverScroller` (`spline.rs`).
    Spline,
    /// UIKit's deceleration (`decay.rs`).
    Decay,
}

/// A fling along its curve from `from`, in the direction `dir` (1 or -1), released at `speed` dp/s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fling {
    from: f32,
    dir: f32,
    speed: f32,
    distance: f32,
    duration_ms: f32,
    elapsed_ms: f32,
    curve: Curve,
}

impl Fling {
    /// In dp after `elapsed_ms`.
    fn travelled(&self, elapsed_ms: f32) -> f32 {
        match self.curve {
            Curve::Spline => self.distance * spline(elapsed_ms / self.duration_ms).0,
            Curve::Decay => decay_offset(self.speed, elapsed_ms.min(self.duration_ms)),
        }
    }

    /// When the content has gone `distance_dp`, in ms after the release, and its speed then in
    /// dp/s.
    fn crossing(&self, distance_dp: f32) -> (f32, f32) {
        match self.curve {
            Curve::Spline => {
                let (t, slope) = spline_time_at(distance_dp / self.distance);
                (
                    t * self.duration_ms,
                    slope * self.distance / self.duration_ms * 1_000.0,
                )
            }
            Curve::Decay => decay_time_at(self.speed, distance_dp),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Motion {
    Idle,
    /// Follows the finger: without resistance the offset is `from - (finger - at)`. `from` and `at`
    /// are the offset and the finger's position when the drag began. `caught` is how far past the
    /// start and the end the content was then: that much follows the finger 1:1, and the rest is
    /// resisted. `finger` is where the finger is now.
    Dragging {
        from: f32,
        at: f32,
        caught: (f32, f32),
        finger: f32,
    },
    Flinging(Fling),
    /// Follows a fling that the host runs (`glide.rs`).
    Gliding(Glide),
    /// Springs towards `edge`. `side` is -1 before the start and 1 past the end.
    Settling {
        edge: f32,
        side: f32,
        v: f32,
    },
    /// Springs to `to` with [`ANIMATED_SCROLL`]. After [`Scroll::shift`] the target can lie out of
    /// the range until [`Scroll::correct`] clamps it.
    Animating {
        to: f32,
        v: f32,
    },
}

/// What moved the content last, for a measured list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LastMove {
    /// A handle's row call.
    RowCall,
    /// A screen reader's page.
    Page,
    Other,
}

/// See the module docs.
#[derive(Debug)]
pub(super) struct Scroll {
    /// In dp. Out of `0..=max` while overscrolled.
    pub(super) offset: f32,
    /// The content's length less the viewport's, at least 0.
    pub(super) max: f32,
    viewport: f32,
    /// The content inset at the viewport's start and end, in dp.
    lead: f32,
    trail: f32,
    /// Whether the sizes come from a layout.
    known: bool,
    pub(super) motion: Motion,
    last_move: LastMove,
    /// The limits of the last release. A bounce that is thrown back into the content uses them too.
    fling_config: FlingConfig,
    /// Physical pixels per dp.
    scale: f32,
    frame: RestFrame,
    /// The frame length by which this step's rest is judged, in ms (see [`Scroll::advance_by`]).
    rest_ms: f32,
    /// Whether a drag down at the start is a pull to refresh, which holds the content.
    pulls: bool,
    /// How far this drag has pulled, in dp. Read it through [`Scroll::pull`].
    pulled: f32,
}

/// Asks the host to run a fling at a speed in dp/s, and returns whether it will.
pub(super) type StartHost<'a> = dyn FnMut(f32) -> bool + 'a;

/// What shows for `x` dp past an edge: [`RESISTANCE`] of it at first, and never as much as `cap`.
pub(crate) fn rubber(x: f32, cap: f32) -> f32 {
    if cap <= 0.0 || x <= 0.0 {
        return 0.0;
    }
    cap * RESISTANCE * x / (cap + RESISTANCE * x)
}

/// The inverse of [`rubber`].
pub(crate) fn unrubber(r: f32, cap: f32) -> f32 {
    if cap <= 0.0 || r <= 0.0 {
        return 0.0;
    }
    let r = r.min(cap * 0.999);
    cap * r / (RESISTANCE * (cap - r))
}

/// What shows for `x` dp past an edge when the drag began `caught` dp past it.
fn past(x: f32, caught: f32, cap: f32) -> f32 {
    if x <= caught {
        x
    } else {
        rubber(unrubber(caught, cap) + (x - caught), cap).max(caught)
    }
}

impl Scroll {
    pub(super) fn new(offset: f32) -> Scroll {
        Scroll {
            offset: finite(offset).max(0.0),
            max: 0.0,
            viewport: 0.0,
            lead: 0.0,
            trail: 0.0,
            known: false,
            motion: Motion::Idle,
            last_move: LastMove::Other,
            fling_config: FlingConfig::default(),
            scale: 1.0,
            frame: RestFrame::new(),
            rest_ms: 0.0,
            pulls: false,
            pulled: 0.0,
        }
    }

    /// Makes a drag down at the start a pull, which holds the content.
    pub(super) fn hold_pulls(&mut self) {
        self.pulls = true;
    }

    /// How far the finger pulls the content past the start, in dp of its own move. 0 without a
    /// drag.
    pub(super) fn pull(&self) -> f32 {
        if self.dragging() { self.pulled } else { 0.0 }
    }

    pub(super) fn set_scale(&mut self, scale: f32) {
        self.scale = valid_scale(scale);
    }

    /// In dp.
    pub(super) fn set_insets(&mut self, lead: f32, trail: f32) {
        self.lead = finite(lead).max(0.0);
        self.trail = finite(trail).max(0.0);
    }

    /// The part of the viewport between the insets, `lo..hi` in dp, or all of it when they leave
    /// nothing.
    fn visible(&self) -> (f32, f32) {
        let (lo, hi) = (self.lead, self.viewport - self.trail);
        if hi > lo {
            (lo, hi)
        } else {
            (0.0, self.viewport)
        }
    }

    fn cap(&self) -> f32 {
        self.viewport * MAX_OVERSCROLL
    }

    pub(super) fn in_range(&self, o: f32) -> bool {
        (0.0..=self.max).contains(&o)
    }

    /// The offset shown for an unresisted offset `raw`.
    fn band(&self, raw: f32, caught: (f32, f32)) -> f32 {
        let cap = self.cap();
        if raw < 0.0 {
            -past(-raw, caught.0, cap)
        } else if raw > self.max {
            self.max + past(raw - self.max, caught.1, cap)
        } else {
            raw
        }
    }

    /// A touch went down. It stops a moving content and holds it. Returns whether to swallow the
    /// tap, which is when the content moved.
    pub(super) fn down(&mut self) -> bool {
        if self.moves_by_itself() {
            self.drag_start(0.0);
            true
        } else {
            false
        }
    }

    /// Whether the content moves without a finger.
    pub(super) fn moves_by_itself(&self) -> bool {
        !matches!(self.motion, Motion::Idle | Motion::Dragging { .. })
    }

    /// A drag began with the finger at `at`.
    pub(super) fn drag_start(&mut self, at: f32) {
        let at = finite(at);
        let caught = ((-self.offset).max(0.0), (self.offset - self.max).max(0.0));
        self.last_move = LastMove::Other;
        self.pulled = 0.0;
        self.motion = Motion::Dragging {
            from: self.offset,
            at,
            caught,
            finger: at,
        };
    }

    pub(super) fn dragging(&self) -> bool {
        matches!(self.motion, Motion::Dragging { .. })
    }

    /// The finger moved to `at`. Ignored if it is not finite.
    pub(super) fn drag_to(&mut self, at: f32) {
        if !at.is_finite() {
            return;
        }
        if let Motion::Dragging {
            from,
            at: start,
            caught,
            ..
        } = self.motion
        {
            let mut raw = from - (at - start);
            if self.pulls {
                // The part past the start is a pull. It is given back first when the finger goes
                // back up.
                self.pulled = (-raw - caught.0).max(0.0);
                raw = raw.max(-caught.0);
            }
            self.offset = self.band(raw, caught);
            self.motion = Motion::Dragging {
                from,
                at: start,
                caught,
                finger: at,
            };
        }
    }

    /// The finger moved by `delta` dp, as in a trackpad scroll.
    pub(super) fn drag_by(&mut self, delta: f32) {
        if let Motion::Dragging { finger, .. } = self.motion {
            self.drag_to(finger + delta);
        }
    }

    pub(super) fn scrollable(&self) -> bool {
        self.known && self.max > 0.0
    }

    /// Where a move of `delta` dp takes the content, or `None` when it cannot move that way. A
    /// positive `delta` goes towards the start.
    fn moved_by(&self, delta: f32) -> Option<f32> {
        if !self.known || !delta.is_finite() {
            return None;
        }
        let to = (self.offset - delta).clamp(0.0, self.max);
        (to != self.offset).then_some(to)
    }

    /// Moves the content by `delta` dp, clamped to the range, and stops any motion. Returns whether
    /// it moved.
    pub(super) fn wheel_step(&mut self, delta: f32) -> bool {
        let Some(to) = self.moved_by(delta) else {
            return false;
        };
        self.offset = to;
        self.motion = Motion::Idle;
        self.last_move = LastMove::Other;
        true
    }

    /// Whether the view takes a trackpad scroll that starts with a move of `delta` dp: only if it
    /// can move that way, so that a view at its edge leaves the scroll to the one around it.
    ///
    /// A `delta` of 0 has no direction. It is also the second offer of a scroll that no view took,
    /// and any view with something to scroll takes it, to stretch at its edge. A move down at the
    /// start of a view with a refresh is a pull.
    pub(super) fn takes_begin(&self, delta: f32) -> bool {
        if self.pulls && self.known && delta >= 0.0 && self.offset <= 0.0 {
            return true;
        }
        if delta == 0.0 {
            self.scrollable()
        } else {
            self.moved_by(delta).is_some()
        }
    }

    pub(super) fn phase(&self) -> ScrollPhase {
        match self.motion {
            Motion::Idle => ScrollPhase::Idle,
            Motion::Dragging { .. } => ScrollPhase::Dragging,
            Motion::Flinging(_) | Motion::Gliding(_) => ScrollPhase::Flinging,
            Motion::Settling { .. } => ScrollPhase::Bouncing,
            Motion::Animating { .. } => ScrollPhase::Animating,
        }
    }

    /// Whether the content follows a fling that the host runs.
    pub(super) fn gliding(&self) -> bool {
        matches!(self.motion, Motion::Gliding(_))
    }

    /// The finger lifted at `finger_v` dp/s. In range the content flings, and past an edge it
    /// springs back. Returns whether it moves on. `config` is checked here, as an app can write bad
    /// limits into `Env::fling`.
    pub(super) fn release_with(
        &mut self,
        finger_v: f32,
        config: FlingConfig,
        start_host: &mut StartHost<'_>,
    ) -> bool {
        if !matches!(self.motion, Motion::Dragging { .. }) {
            return !matches!(self.motion, Motion::Idle);
        }
        self.fling_config = config.checked();
        let max = self.fling_config.max_speed;
        let v = (-finite(finger_v)).clamp(-max, max);
        // The release of a pull is no fling into the start.
        let v = if self.pulled > 0.0 { v.max(0.0) } else { v };
        if self.in_range(self.offset) {
            self.fling_with(v, start_host)
        } else {
            self.settle(v)
        }
    }

    #[cfg(test)]
    pub(super) fn release(&mut self, finger_v: f32) -> bool {
        self.release_with(finger_v, self.fling_config, &mut |_| false)
    }

    /// Flings from the current offset at `v` dp/s, on the host if `start_host` takes it. Returns
    /// whether the content moves.
    ///
    /// The host and the decay are held to `max_speed`, which a bounce that is thrown back can
    /// exceed. The spline is not.
    pub(super) fn fling_with(&mut self, v: f32, start_host: &mut StartHost<'_>) -> bool {
        let speed = v.abs().min(self.fling_config.max_speed);
        if v.abs() >= self.fling_config.min_speed && start_host(speed) {
            self.motion = Motion::Gliding(Glide::new(self.offset, v.signum() * speed));
            return true;
        }
        match self.fling_config.curve {
            FlingCurve::Decay => self.fling_on_decay(v.signum() * speed),
            _ => self.fling_on_spline(v),
        }
    }

    /// On the spline.
    #[cfg(test)]
    pub(super) fn fling(&mut self, v: f32) -> bool {
        self.fling_on_spline(v)
    }

    /// Returns whether the content moves.
    fn fling_on_spline(&mut self, v: f32) -> bool {
        let (distance, duration_ms) = fling_extent(v);
        if v.abs() < self.fling_config.min_speed || !(distance > 0.0 && duration_ms > 0.0) {
            self.motion = Motion::Idle;
            return false;
        }
        self.motion = Motion::Flinging(Fling {
            from: self.offset,
            dir: v.signum(),
            speed: v.abs(),
            distance,
            duration_ms,
            elapsed_ms: 0.0,
            curve: Curve::Spline,
        });
        true
    }

    /// Returns whether the content moves.
    fn fling_on_decay(&mut self, v: f32) -> bool {
        let speed = v.abs();
        let duration_ms = decay_duration_ms(speed, DECAY_STOP_SPEED);
        if speed < self.fling_config.min_speed || duration_ms <= 0.0 {
            self.motion = Motion::Idle;
            return false;
        }
        self.motion = Motion::Flinging(Fling {
            from: self.offset,
            dir: v.signum(),
            speed,
            distance: decay_offset(speed, duration_ms),
            duration_ms,
            elapsed_ms: 0.0,
            curve: Curve::Decay,
        });
        true
    }

    /// Springs to the nearest edge from the current offset, starting at `v`. Returns whether the
    /// content moves.
    pub(super) fn settle(&mut self, v: f32) -> bool {
        let edge = self.offset.clamp(0.0, self.max);
        let d = self.offset - edge;
        if d == 0.0 && v == 0.0 {
            self.motion = Motion::Idle;
            return false;
        }
        let side = if d != 0.0 { d.signum() } else { v.signum() };
        // A critically damped spring that leaves its target at v₀ peaks v₀ / (ω·e) away from it.
        // Limits the speed so the bounce stays within the cap.
        let outward = self.cap() * BOUNCE.angular_frequency() * std::f32::consts::E;
        let v = if v * side > 0.0 {
            side * v.abs().min(outward)
        } else {
            v
        };
        self.motion = Motion::Settling { edge, side, v };
        true
    }

    /// [`Scroll::advance`] without a host.
    #[cfg(test)]
    pub(super) fn step(&mut self, dt_ms: f32) -> bool {
        self.advance(dt_ms, None, &mut |_| false)
    }

    /// Moves on by a frame of `dt_ms` and returns whether the content still moves. A glide follows
    /// the host's latest `report`.
    ///
    /// The first call after a start gets the time since the start, which can be very short, so a
    /// bounce's rest is judged through [`RestFrame`].
    pub(super) fn advance(
        &mut self,
        dt_ms: f32,
        report: Option<FlingSample>,
        start_host: &mut StartHost<'_>,
    ) -> bool {
        self.rest_ms = self.frame.judge_by(dt_ms);
        self.advance_by(dt_ms, report, start_host)
    }

    /// Moves on by `dt_ms`, which can be the rest of a frame after the content reached an edge. The
    /// bounce's rest is still judged by the whole frame. By the rest of it a fling that arrives
    /// late would look slow and not bounce.
    pub(super) fn advance_by(
        &mut self,
        dt_ms: f32,
        report: Option<FlingSample>,
        start_host: &mut StartHost<'_>,
    ) -> bool {
        let dt_ms = finite(dt_ms).max(0.0);
        match self.motion {
            Motion::Idle | Motion::Dragging { .. } => false,
            Motion::Flinging(f) => self.step_fling(f, dt_ms),
            Motion::Gliding(g) => self.follow(g, report, dt_ms, start_host),
            Motion::Settling { edge, side, v } => {
                self.step_bounce(edge, side, v, dt_ms, start_host)
            }
            Motion::Animating { to, v } => self.step_animation(to, v, dt_ms),
        }
    }

    /// Returns whether it still moves.
    fn step_animation(&mut self, to: f32, v: f32, dt_ms: f32) -> bool {
        let (mut offset, mut v) = (self.offset, v);
        let moving = spring_toward(
            ANIMATED_SCROLL,
            &mut offset,
            &mut v,
            to,
            (dt_ms, self.rest_ms),
            self.scale,
        );
        self.offset = offset;
        self.motion = if moving {
            Motion::Animating { to, v }
        } else {
            Motion::Idle
        };
        moving
    }

    /// Springs the content to `to`, clamped into the range, in place of any other motion. Before
    /// the sizes are known it jumps. Returns whether the content moves on by itself.
    pub(super) fn animate_to(&mut self, to: f32) -> bool {
        if !to.is_finite() {
            return self.moves_by_itself();
        }
        if !self.known {
            self.jump(to);
            return false;
        }
        let to = to.clamp(0.0, self.max);
        let span = MAX_ANIMATED_VIEWPORTS as f32 * self.viewport;
        if (to - self.offset).abs() > span {
            self.offset = to - (to - self.offset).signum() * span;
        }
        self.last_move = LastMove::Other;
        if self.offset == to {
            self.motion = Motion::Idle;
            return false;
        }
        // From rest, as Compose does. The spring then never passes its target.
        self.motion = Motion::Animating { to, v: 0.0 };
        true
    }

    /// Returns whether it still moves. A step of no time changes nothing.
    fn step_bounce(
        &mut self,
        edge: f32,
        side: f32,
        v: f32,
        dt_ms: f32,
        start_host: &mut StartHost<'_>,
    ) -> bool {
        if dt_ms <= 0.0 {
            return true;
        }
        let (mut d, mut v) = (self.offset - edge, v);
        let moving = spring_toward(
            BOUNCE,
            &mut d,
            &mut v,
            0.0,
            (dt_ms, self.rest_ms),
            self.scale,
        );
        if d * side < 0.0 {
            // Thrown back over the edge into the content: flings on from there.
            self.offset = edge + d;
            return if self.in_range(self.offset) {
                self.fling_with(v, start_host)
            } else {
                self.settle(v)
            };
        }
        if !moving {
            self.offset = edge;
            self.motion = Motion::Idle;
            return false;
        }
        self.offset = edge + side * (d * side).min(self.cap());
        self.motion = Motion::Settling { edge, side, v };
        true
    }

    fn step_fling(&mut self, f: Fling, dt_ms: f32) -> bool {
        let elapsed_ms = f.elapsed_ms + dt_ms;
        let at = f.from + f.dir * f.travelled(elapsed_ms);
        if !self.in_range(at) {
            // It crossed an edge in this step. The spring takes over at the speed it had there, for
            // the rest of the step.
            let edge = at.clamp(0.0, self.max);
            let (time_ms, speed) = f.crossing((edge - f.from) * f.dir);
            let v = f.dir * speed;
            let left = (elapsed_ms - time_ms).max(0.0);
            self.offset = edge;
            return self.settle(v) && self.advance_by(left, None, &mut |_| false);
        }
        self.offset = at;
        if elapsed_ms >= f.duration_ms {
            self.motion = Motion::Idle;
            return false;
        }
        self.motion = Motion::Flinging(Fling { elapsed_ms, ..f });
        true
    }

    /// Takes new sizes along the axis, in dp. An offset out of the new range is clamped, which
    /// stops a fling. Returns whether the content stopped moving.
    pub(super) fn set_sizes(&mut self, viewport: f32, content: f32) -> bool {
        let (viewport, content) = (finite(viewport).max(0.0), finite(content).max(0.0));
        let (old_viewport, old_max) = (self.viewport, self.max);
        self.viewport = viewport;
        self.max = (content - viewport).max(0.0);
        self.known = viewport > 0.0;
        if !self.known {
            return false;
        }
        match self.motion {
            Motion::Dragging { finger, .. }
                if self.max != old_max || self.viewport != old_viewport =>
            {
                self.regrab(finger, old_max);
                false
            }
            Motion::Idle | Motion::Flinging(_) | Motion::Gliding(_)
                if !self.in_range(self.offset) =>
            {
                self.offset = self.offset.clamp(0.0, self.max);
                self.motion = Motion::Idle;
                true
            }
            Motion::Settling { side, v, .. } => {
                let edge = if side < 0.0 { 0.0 } else { self.max };
                self.motion = Motion::Settling { edge, side, v };
                false
            }
            Motion::Animating { to, v } => self.retarget(to, v),
            _ => false,
        }
    }

    /// The range changed under an animated scroll. A target that had to move is sprung to from
    /// rest, as the spring could pass it at its old speed. Returns whether the content stopped
    /// moving.
    fn retarget(&mut self, to: f32, v: f32) -> bool {
        let clamped = to.clamp(0.0, self.max);
        let (to, v) = if clamped == to {
            (to, v)
        } else {
            (clamped, 0.0)
        };
        if !self.in_range(self.offset) {
            self.offset = self.offset.clamp(0.0, self.max);
        }
        if self.offset == to {
            self.motion = Motion::Idle;
            return true;
        }
        self.motion = Motion::Animating { to, v };
        false
    }

    /// The sizes changed under a finger. The content stays where it is, except that past the new
    /// end it shows no further out than it did past the old one. Without this, rows removed under
    /// the finger would leave the list blank until the release.
    ///
    /// A pull keeps its length, so a refresh that inserts rows does not take it back.
    fn regrab(&mut self, finger: f32, old_max: f32) {
        let pulled = self.pulled;
        let cap = self.cap();
        if self.offset > self.max {
            let past_old_end = (self.offset - old_max).max(0.0);
            self.offset = self.max + past_old_end.min(cap);
        } else {
            self.offset = self.offset.max(-cap);
        }
        self.drag_start(finger);
        if pulled > 0.0
            && self.offset <= 0.0
            && let Motion::Dragging { from, .. } = &mut self.motion
        {
            *from -= pulled;
            self.pulled = pulled;
        }
    }

    pub(super) fn last_move(&self) -> LastMove {
        self.last_move
    }

    /// In dp. 0 until the sizes are known.
    pub(super) fn viewport(&self) -> f32 {
        self.viewport
    }

    /// The jump or the animated scroll that just started goes to a list's row. The list keeps the
    /// target on that row until something else moves the content.
    pub(super) fn bring_row(&mut self) {
        self.last_move = LastMove::RowCall;
    }

    /// Rows above the ones in view changed their height. The content moves by `by` dp with them and
    /// is now `content` dp long. Every motion goes on, and an overscroll stays as it is.
    ///
    /// `row_top` is where the row of a row call lies now. An animated scroll goes on to it, and a
    /// content at rest is put there.
    ///
    /// Call it before [`Scroll::set_sizes`] gets the new sizes, which would otherwise stop a fling
    /// past the old end.
    pub(super) fn correct(&mut self, by: f32, content: f32, row_top: Option<f32>) {
        if !by.is_finite() || !content.is_finite() || row_top.is_some_and(|top| !top.is_finite()) {
            return;
        }
        if !self.known {
            self.shift(by);
            if let Some(top) = row_top {
                self.offset = top.max(0.0);
            }
            return;
        }
        let max = (content - self.viewport).max(0.0);
        // Where the old end lies after the move, and how far past it the view is.
        let old_end = self.max + by;
        let past = (self.offset - self.max).max(0.0);
        if self.in_range(self.offset) {
            self.shift((self.offset + by).clamp(0.0, max) - self.offset);
            self.offset = self.offset.clamp(0.0, max);
        } else {
            self.shift(by);
        }
        self.max = max;
        match self.motion {
            Motion::Idle => {
                if let Some(top) = row_top {
                    self.offset = top.clamp(0.0, max);
                }
            }
            Motion::Dragging { finger, .. } if max != old_end => self.regrab(finger, old_end),
            Motion::Settling { side, v, .. } if side > 0.0 => {
                // A grid's new width can shorten the content by more than the view moves.
                self.offset = self.offset.min(max + past);
                self.motion = Motion::Settling { edge: max, side, v };
            }
            Motion::Animating { to, v } => {
                self.aim(row_top.unwrap_or(to).clamp(0.0, max), v);
            }
            _ => {}
        }
    }

    /// Sends an animated scroll on to `to`. Up to a speed of its angular frequency times the
    /// distance, a critically damped spring does not pass its target, so a faster one is slowed
    /// down.
    fn aim(&mut self, to: f32, v: f32) {
        let ahead = to - self.offset;
        let most = ahead * ANIMATED_SCROLL.angular_frequency();
        self.motion = Motion::Animating {
            to,
            v: v.clamp(most.min(0.0), most.max(0.0)),
        };
    }

    /// Moves the offset and the reference of every motion by `delta` dp, so the motion goes on as
    /// if nothing had moved. A target before the content and the start edge stay, as the change
    /// lies after them. Clamps nothing: [`Scroll::correct`] does.
    pub(super) fn shift(&mut self, delta: f32) {
        if !delta.is_finite() {
            return;
        }
        let before = self.offset;
        self.offset += delta;
        self.motion = match self.motion {
            Motion::Idle => Motion::Idle,
            Motion::Dragging {
                from,
                at,
                caught,
                finger,
            } => Motion::Dragging {
                from: from + delta,
                at,
                caught,
                finger,
            },
            Motion::Flinging(f) => Motion::Flinging(Fling {
                from: f.from + delta,
                ..f
            }),
            Motion::Gliding(g) => Motion::Gliding(g.shifted(delta)),
            Motion::Settling { edge, side, v } => Motion::Settling {
                edge: if side > 0.0 { edge + delta } else { edge },
                side,
                v,
            },
            Motion::Animating { to, v } => Motion::Animating {
                to: if to >= before { to + delta } else { to },
                v,
            },
        };
    }

    /// Jumps to `to` and stops any motion. Returns whether it jumped: not to a value that is not
    /// finite.
    pub(super) fn jump(&mut self, to: f32) -> bool {
        if !to.is_finite() {
            return false;
        }
        self.offset = if self.known {
            to.clamp(0.0, self.max)
        } else {
            to.max(0.0)
        };
        self.motion = Motion::Idle;
        self.last_move = LastMove::Other;
        true
    }

    /// Jumps by a page: the visible part less [`PAGE_OVERLAP`], but at least half of it. Returns
    /// whether the content moved.
    pub(super) fn page(&mut self, step: ScrollStep) -> bool {
        if !self.known {
            return false;
        }
        let from = self.offset.clamp(0.0, self.max);
        // What a bar covers has not been read.
        let (lo, hi) = self.visible();
        let span = hi - lo;
        let length = (span - PAGE_OVERLAP).max(span / 2.0);
        let to = match step {
            ScrollStep::Back => from - length,
            ScrollStep::Forward => from + length,
            // A step added later.
            _ => return false,
        }
        .clamp(0.0, self.max);
        if to == from {
            return false;
        }
        self.jump(to);
        self.last_move = LastMove::Page;
        true
    }

    /// Scrolls the least it can to show `top..bottom`, in dp of the viewport, between the insets.
    /// Refused during a drag: the view asks again after it. Returns whether it jumped.
    pub(super) fn reveal(&mut self, top: f32, bottom: f32) -> bool {
        if !self.known || !(top.is_finite() && bottom.is_finite()) || self.dragging() {
            return false;
        }
        let (lo, hi) = self.visible();
        let delta = if top >= lo && bottom <= hi {
            return false;
        } else if top < lo || bottom - top > hi - lo {
            top - lo
        } else {
            bottom - hi
        };
        self.jump(self.offset + delta)
    }
}
