//! The scroll physics: the content's motion (drag, fling, bounce) as a state machine with no
//! signals and no runtime, fed events, frames and the host's fling reports by the view.

use framebind_core::{FlingConfig, FlingCurve, FlingSample, ScrollStep, SpringConfig};

use super::decay::{decay_duration_ms, decay_offset, decay_time_at};
use super::finite;
use super::glide::Glide;
use super::phase::ScrollPhase;
use super::spline::{fling_extent, spline, spline_time_at};
use crate::settle::{RestFrame, spring_toward, valid_scale};

/// The furthest the content goes past an edge, as a share of the viewport.
const MAX_OVERSCROLL: f32 = 0.25;
/// How much of the finger's movement past an edge the content follows at first.
const RESISTANCE: f32 = 0.55;
/// The spring that brings the content back to an edge.
const BOUNCE: SpringConfig = SpringConfig::SNAPPY;
/// An accessibility page keeps this much (dp) of what showed in view, so the reader keeps
/// its place.
const PAGE_OVERLAP: f32 = 48.0;
/// The spring of an animated scroll ([`Scroll::animate_to`]): Compose's default for
/// `ScrollState.animateScrollTo` and `LazyListState.animateScrollBy`, `spring()`, which is
/// critically damped (`DampingRatioNoBouncy`) at `StiffnessMedium`, 1,500.
const ANIMATED_SCROLL: SpringConfig = SpringConfig::new(1_500.0, 1.0);
/// The most viewports an animated scroll moves through. A target further away is jumped to
/// this far short of it first, so a scroll to the far end of a long list builds the rows of
/// these viewports and of the one it lands on, not every row on the way.
pub(super) const MAX_ANIMATED_VIEWPORTS: u32 = 3;

/// The speed, in dp/s, at which a decay is over. Under it the content moves less than a
/// hundredth of a dp in a frame, and what a decay has left to run is under half a dp
/// (0.4995 times this speed).
pub(super) const DECAY_STOP_SPEED: f32 = 0.5;

/// The motion a fling in the framework follows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Curve {
    /// Android's `OverScroller` spline (`spline.rs`).
    Spline,
    /// UIKit's deceleration (`decay.rs`).
    Decay,
}

/// A fling in the framework along its curve from `from`, in direction `dir` (±1), released at
/// `speed` dp/s. It covers `distance` dp in `duration_ms`.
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
    /// How far along the fling the content is `elapsed_ms` after the release, in dp.
    fn travelled(&self, elapsed_ms: f32) -> f32 {
        match self.curve {
            Curve::Spline => self.distance * spline(elapsed_ms / self.duration_ms).0,
            Curve::Decay => decay_offset(self.speed, elapsed_ms.min(self.duration_ms)),
        }
    }

    /// When the content has gone `distance_dp` along the fling, in ms after the release, and
    /// how fast it moves then, in dp/s.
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

/// What moves the content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Motion {
    Idle,
    /// Following the finger: the unresisted offset is `from − (finger − at)`, where `from` is
    /// the offset at the claim (or at the down that stopped a fling, until the pan claims) and
    /// `at` the finger's position along the axis then (dp from its `Down`). `caught` is how far
    /// past the start and past the end the content was when it was grabbed: that much
    /// overscroll follows the finger 1:1, the rest is resisted.
    /// `finger` is where the finger is now, so the drag can be grabbed again from there when
    /// the sizes change under it.
    Dragging {
        from: f32,
        at: f32,
        caught: (f32, f32),
        finger: f32,
    },
    Flinging(Fling),
    /// Following a fling the host runs, from its reports (see `glide.rs`).
    Gliding(Glide),
    /// A spring towards `edge`, from the `side` of it the content is on (−1 before the start,
    /// +1 past the end).
    Settling {
        edge: f32,
        side: f32,
        v: f32,
    },
    /// An animated scroll the app asked for: [`ANIMATED_SCROLL`] towards `to`, in the range,
    /// at `v` dp/s. After a shift ([`Scroll::shift`]) `to` can lie out of the range until the
    /// rest of [`Scroll::correct`] clamps it.
    Animating {
        to: f32,
        v: f32,
    },
}

/// What moved the content last, for a list that keeps its rows still.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LastMove {
    /// A handle's row call: the content goes to a list's row, or rests there.
    RowCall,
    /// An accessibility page.
    Page,
    /// Anything else.
    Other,
}

/// The scroll physics, with no signals: the view feeds it events and frames.
#[derive(Debug)]
pub(super) struct Scroll {
    /// The offset shown, in dp (beyond `0..=max` while overscrolled).
    pub(super) offset: f32,
    /// The end of the scroll range: content length − viewport length, at least 0.
    pub(super) max: f32,
    viewport: f32,
    /// The content inset at the viewport's start and end, in dp (see `ContentInset`): the bars
    /// that lie over the content there. A reveal and a page use the box between them.
    lead: f32,
    trail: f32,
    /// The sizes came from a layout (before that, nothing is clamped from above).
    known: bool,
    pub(super) motion: Motion,
    /// What moved the content last, as a measured list has to know it.
    last_move: LastMove,
    /// The fling limits of the last release (checked), which the bounce's throw-back keeps;
    /// the default's before one.
    fling_config: FlingConfig,
    /// Physical pixels per dp, for the bounce's rest rule ([`Scroll::set_scale`]); 1 until the
    /// view says.
    scale: f32,
    /// The frames the bounce's rest is judged by (see [`Scroll::advance`]).
    frame: RestFrame,
    /// The frame, in ms, that the rest of the step in progress is judged by: not the part of
    /// it a hand-over to the bounce has left (see [`Scroll::advance_by`]).
    rest_ms: f32,
    /// A drag down at the start is a pull (the view has a refresh): the content stays there.
    pulls: bool,
    /// How far the finger pulled past the start in this drag, in dp; read it through
    /// [`Scroll::pull`], as only a drag has one.
    pulled: f32,
}

/// Asks the host to run a fling at a speed (dp/s, above 0) along the view's axis, and says
/// whether it will (see `HostFling::start`). The physics alone has none: `|_| false`.
pub(super) type StartHost<'a> = dyn FnMut(f32) -> bool + 'a;

/// `x` dp past an edge, resisted: starts at [`RESISTANCE`] of the finger and never reaches
/// `cap`.
pub(crate) fn rubber(x: f32, cap: f32) -> f32 {
    if cap <= 0.0 || x <= 0.0 {
        return 0.0;
    }
    cap * RESISTANCE * x / (cap + RESISTANCE * x)
}

/// The inverse of [`rubber`]: the finger distance that shows `r` past the edge.
pub(crate) fn unrubber(r: f32, cap: f32) -> f32 {
    if cap <= 0.0 || r <= 0.0 {
        return 0.0;
    }
    let r = r.min(cap * 0.999);
    cap * r / (RESISTANCE * (cap - r))
}

/// What shows `x` dp (unresisted) past an edge when `caught` dp of it were grabbed there:
/// 1:1 up to `caught`, then resisted, continuing from it.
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

    /// Makes a drag down at the start a pull, which holds the content there, instead of a
    /// stretch past the edge. A fling into the start bounces as before.
    pub(super) fn hold_pulls(&mut self) {
        self.pulls = true;
    }

    /// How far the finger holds the content pulled past the start, in dp of the finger's own
    /// move; 0 with no drag.
    pub(super) fn pull(&self) -> f32 {
        if self.dragging() { self.pulled } else { 0.0 }
    }

    /// The physical pixels per dp the content is drawn at (1 when it is not a positive number).
    pub(super) fn set_scale(&mut self, scale: f32) {
        self.scale = valid_scale(scale);
    }

    /// The content inset at the viewport's start and end, in dp (finite and at least 0, as
    /// `ContentInset` keeps them).
    pub(super) fn set_insets(&mut self, lead: f32, trail: f32) {
        self.lead = finite(lead).max(0.0);
        self.trail = finite(trail).max(0.0);
    }

    /// The part of the viewport no bar covers, `lo..hi` in dp from its start: the viewport less
    /// the insets, or the whole viewport when the insets leave nothing between them.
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

    /// The offset shown for an unresisted offset `raw` of a drag that caught `caught`.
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

    /// A touch went down. Returns whether it is swallowed (no tap): while the content moves.
    /// A fling, a bounce or an animated scroll stops and the finger holds the content where it
    /// shows: a drag with no movement, as a trackpad scroll's begin starts (past an edge, the
    /// overscroll it caught follows the finger 1:1 back towards the edge).
    pub(super) fn down(&mut self) -> bool {
        if self.moves_by_itself() {
            self.drag_start(0.0);
            true
        } else {
            false
        }
    }

    /// Whether the content moves with no finger on it: a fling, a glide, a bounce or an
    /// animated scroll.
    pub(super) fn moves_by_itself(&self) -> bool {
        !matches!(self.motion, Motion::Idle | Motion::Dragging { .. })
    }

    /// The pan claimed with the finger at `at`. Grabbed past an edge, the content stays where
    /// it is shown and follows the finger 1:1 back towards the edge.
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

    /// Whether a finger is dragging the content.
    pub(super) fn dragging(&self) -> bool {
        matches!(self.motion, Motion::Dragging { .. })
    }

    /// The finger moved to `at`. Not finite: ignored.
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
                // Past the start by more than it was grabbed at: a pull, given back first when
                // the finger goes back up.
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

    /// The finger moved by `delta` dp since its last position (a trackpad scroll's update).
    /// Ignored unless dragging.
    pub(super) fn drag_by(&mut self, delta: f32) {
        if let Motion::Dragging { finger, .. } = self.motion {
            self.drag_to(finger + delta);
        }
    }

    /// Whether there is content to scroll to: the sizes are known and it is longer than the
    /// viewport.
    pub(super) fn scrollable(&self) -> bool {
        self.known && self.max > 0.0
    }

    /// Where the content would be after a move of `delta` dp (a drag of that length: a positive
    /// delta shows content from before the start), clamped to the range, when that is not where
    /// it is now. `None` at the edge the move points at, before the sizes are known and for a
    /// delta that is not finite.
    fn moved_by(&self, delta: f32) -> Option<f32> {
        if !self.known || !delta.is_finite() {
            return None;
        }
        let to = (self.offset - delta).clamp(0.0, self.max);
        (to != self.offset).then_some(to)
    }

    /// A wheel notch moves the content by `delta` dp, clamped to the range: no rubber band, no
    /// fling. It stops any motion, as a jump does. Returns whether the content moved: not at the
    /// edge the step points at (see [`Scroll::moved_by`]).
    pub(super) fn wheel_step(&mut self, delta: f32) -> bool {
        let Some(to) = self.moved_by(delta) else {
            return false;
        };
        self.offset = to;
        self.motion = Motion::Idle;
        self.last_move = LastMove::Other;
        true
    }

    /// Whether a trackpad scroll whose first move is `delta` dp is the view's: when it can move
    /// that way, so a view at its edge passes the scroll outwards. A `delta` of 0 has no
    /// direction (the begin had none, or it is the second offer of a begin no view took with its
    /// move): the view takes it when it has content to scroll, so a list stretches at its edge
    /// when nothing around it can move. A view with a refresh takes a move down at its start
    /// too, however short its content: it is a pull.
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

    /// The phase the motion is in: a fling on the framework's curve and one the host runs are
    /// both `Flinging`.
    pub(super) fn phase(&self) -> ScrollPhase {
        match self.motion {
            Motion::Idle => ScrollPhase::Idle,
            Motion::Dragging { .. } => ScrollPhase::Dragging,
            Motion::Flinging(_) | Motion::Gliding(_) => ScrollPhase::Flinging,
            Motion::Settling { .. } => ScrollPhase::Bouncing,
            Motion::Animating { .. } => ScrollPhase::Animating,
        }
    }

    /// Whether the content follows a fling the host runs.
    pub(super) fn gliding(&self) -> bool {
        matches!(self.motion, Motion::Gliding(_))
    }

    /// The finger lifted, moving at `finger_v` dp/s along the axis, under the host's `config`
    /// (checked here: an app can write bad limits into `Env::fling`). In range it flings, on
    /// the host's fling when `start_host` takes it; past an edge it springs back. Returns
    /// whether the content moves on (a frame ticker is needed). Ignored unless dragging (a jump
    /// during the drag ended it).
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
        // The release of a pull still going down ends there: it is no fling into the start.
        let v = if self.pulled > 0.0 { v.max(0.0) } else { v };
        if self.in_range(self.offset) {
            self.fling_with(v, start_host)
        } else {
            self.settle(v)
        }
    }

    /// [`Scroll::release_with`] for the physics alone: no host, the limits it has.
    #[cfg(test)]
    pub(super) fn release(&mut self, finger_v: f32) -> bool {
        self.release_with(finger_v, self.fling_config, &mut |_| false)
    }

    /// Flings from the current offset at `v` dp/s: on a fling the host runs when `start_host`
    /// takes it, or else on the config's curve (the decay for [`FlingCurve::Decay`], the
    /// spline for any other). Returns whether it moves.
    ///
    /// The host is asked for at most the config's `max_speed`: a release is capped already,
    /// a bounce's throw-back may be faster. The decay is capped the same way; the spline keeps
    /// the speed as given, as it always has.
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

    /// [`Scroll::fling_with`] for the physics alone: on the spline.
    #[cfg(test)]
    pub(super) fn fling(&mut self, v: f32) -> bool {
        self.fling_on_spline(v)
    }

    /// Flings from the current offset at `v` dp/s along the spline. Returns whether it moves.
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

    /// Flings from the current offset at `v` dp/s on the decay. Returns whether it moves.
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

    /// Springs to the nearest edge from the current offset with velocity `v`. Returns whether
    /// it moves.
    pub(super) fn settle(&mut self, v: f32) -> bool {
        let edge = self.offset.clamp(0.0, self.max);
        let d = self.offset - edge;
        if d == 0.0 && v == 0.0 {
            self.motion = Motion::Idle;
            return false;
        }
        let side = if d != 0.0 { d.signum() } else { v.signum() };
        // A critically damped spring leaving its target at v₀ peaks v₀ / (ω·e) away from it:
        // limit an outward velocity so the bounce stays within the cap.
        let outward = self.cap() * BOUNCE.angular_frequency() * std::f32::consts::E;
        let v = if v * side > 0.0 {
            side * v.abs().min(outward)
        } else {
            v
        };
        self.motion = Motion::Settling { edge, side, v };
        true
    }

    /// [`Scroll::advance`] with no host: no report (a glide moves on at its last speed) and no
    /// host to ask (a bounce thrown back into the content flings on the spline). The physics
    /// tests step this way. Returns whether it is still moving. (The name predates host flings;
    /// `scroll/tests/mod.rs` calls it.)
    #[cfg(test)]
    pub(super) fn step(&mut self, dt_ms: f32) -> bool {
        self.advance(dt_ms, None, &mut |_| false)
    }

    /// Moves on by one frame of `dt_ms`, a glide following `report` (the host's latest on its
    /// fling; `None` before the first). A bounce thrown back into the content flings on, on the
    /// host's fling when `start_host` takes it. Returns whether it is still moving.
    ///
    /// `dt_ms` is the time since the last call: the display's frame interval, except on the
    /// first call after a start, which gets the time since the start. A bounce is at rest by
    /// the half-pixel rule, which asks what a frame moves it by, so it is judged by the longer
    /// of this call's time and the one before it (see [`RestFrame`]).
    pub(super) fn advance(
        &mut self,
        dt_ms: f32,
        report: Option<FlingSample>,
        start_host: &mut StartHost<'_>,
    ) -> bool {
        self.rest_ms = self.frame.judge_by(dt_ms);
        self.advance_by(dt_ms, report, start_host)
    }

    /// Moves on by `dt_ms` of the frame `advance` began: all of it, or what is left of it
    /// when the content hands over to the bounce at an edge partway through. The bounce still
    /// judges its rest by the whole frame, never by the leftover: a fling that reaches an edge
    /// late in a frame would look slow, and snap to the edge with no bounce.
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

    /// Steps the animated scroll towards `to` by `dt_ms`. It ends on `to` by [`spring_toward`]'s
    /// half-pixel rule over the whole frame, as a bounce does. Returns whether it still moves.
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

    /// Springs the content to `to`, clamped into the range, from where it shows. A target more
    /// than [`MAX_ANIMATED_VIEWPORTS`] viewports away is jumped to that far short of it first.
    /// It replaces any motion: a drag ends, a fling stops, a bounce springs to the target
    /// instead, and an animated scroll on its way starts again from rest towards the new target.
    /// Before the sizes are known it jumps, and a target where the content rests already moves
    /// nothing. Refused when not finite. Returns whether the content moves on by itself.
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
        // From rest, as Compose's does: a critically damped spring that starts still never
        // passes its target, so the content stays between where it was and the target.
        self.motion = Motion::Animating { to, v: 0.0 };
        true
    }

    /// Steps the spring towards `edge` (see [`Motion::Settling`]) by `dt_ms`. It is at rest, and
    /// snaps to the edge, by [`spring_toward`]'s half-pixel rule over the whole frame (see
    /// [`Scroll::advance_by`]): a bounce under half a pixel out, moving under half a pixel a
    /// frame and not about to move further out, ends where it would show nothing more. A step
    /// of no time leaves the bounce as it is. Returns whether it is still moving.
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
            // Thrown back over the edge into the content: fling on from there.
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
            // It crossed an edge during this step: from the moment it did, the spring takes
            // the velocity it had then, for the rest of the step.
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

    /// New sizes along the axis, in dp. At rest or flinging, an offset out of the new range is
    /// clamped into it (a fling then stops); a bounce retargets its edge; a drag is grabbed
    /// again where the finger is (see [`Scroll::regrab`]). Returns whether the content stopped
    /// moving.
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

    /// The range changed under an animated scroll to `to` at `v` dp/s: the target moves into
    /// the new range, and an offset out of it is clamped into it, as at rest. A target that
    /// moved is sprung to from rest: at its old speed the spring would pass a target that came
    /// nearer, past the new end. Returns whether the content stopped moving: it shows the target
    /// already.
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

    /// The sizes changed under a finger at `finger` (the end of the range was `old_max`): the
    /// content stays where it shows, except that past the new end it shows no further out than
    /// it did past the old one (at most the overscroll cap), and the drag goes on from there as
    /// if just grabbed. Without it, rows removed under the finger leave the offset far past the
    /// new end until the release, and a list shows nothing.
    ///
    /// A pull stays as far as it is: a refresh that puts rows in does not take it back.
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

    /// What moved the content last.
    pub(super) fn last_move(&self) -> LastMove {
        self.last_move
    }

    /// The length of the viewport in dp; 0 until the sizes are known.
    pub(super) fn viewport(&self) -> f32 {
        self.viewport
    }

    /// The jump or the animated scroll that just started goes to a list's row: the list keeps
    /// the target on the row's top ([`Scroll::correct`]) until something else moves the content
    /// (a drag, a wheel step, a jump, another animated scroll).
    pub(super) fn bring_row(&mut self) {
        self.last_move = LastMove::RowCall;
    }

    /// The rows of a list changed height above the ones in view: the content moves by `by` dp
    /// with them, and its length is `content` dp from now on. Every motion goes on as if nothing
    /// moved ([`Scroll::shift`]), and an overscroll stays as far out as it is. An offset in the
    /// range stays in the new one.
    ///
    /// `row_top` is where the top of the row a row call asked for lies now: an animated scroll
    /// goes on to it at its speed, and content at rest is put there, as near as the range allows.
    ///
    /// It comes before the layout's new sizes ([`Scroll::set_sizes`]), which then find the range
    /// they expect: after them a fling past the old end would have stopped, and a drag past it
    /// would count the move as overscroll.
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
        // Where the old end lies once it moved with the content, and how far past it the view is.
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
                // A grid's new width can shorten the content by more than the view moves: the bounce
                // goes on no further out than it was.
                self.offset = self.offset.min(max + past);
                self.motion = Motion::Settling { edge: max, side, v };
            }
            Motion::Animating { to, v } => {
                self.aim(row_top.unwrap_or(to).clamp(0.0, max), v);
            }
            _ => {}
        }
    }

    /// Sends an animated scroll moving at `v` dp/s on to `to`. A target that came nearer is not
    /// passed: the critically damped spring reaches a target `d` dp ahead without passing it up
    /// to a speed of `d` times its angular frequency, so a faster one is slowed to that, and one
    /// whose target is behind it now starts again from rest.
    fn aim(&mut self, to: f32, v: f32) {
        let ahead = to - self.offset;
        let most = ahead * ANIMATED_SCROLL.angular_frequency();
        self.motion = Motion::Animating {
            to,
            v: v.clamp(most.min(0.0), most.max(0.0)),
        };
    }

    /// Moves the offset by `delta` dp and every motion's reference with it, so the motion goes
    /// on as if nothing moved: a drag's start offset (the finger keeps the content it holds), a
    /// fling's start, a glide's base (the host's distance is the same), an animated scroll's
    /// target past the content (the rows that took the change lie before it), and a bounce's edge
    /// at the end (the end moves with the content). A target before the content, and the edge of a
    /// bounce at the start, stay: what changed lies after them. Nothing stops and the phase
    /// stays. It clamps nothing and does not move the end of the range: [`Scroll::correct`]
    /// does. Refused when not finite.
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

    /// Jumps to `to` (clamped once the sizes are known), stopping any motion, even when it is
    /// where the content already is. Refused when not finite. Returns whether it jumped.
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

    /// Jumps a page towards `step` from where the content shows (clamped into the range): a
    /// viewport less [`PAGE_OVERLAP`], or half a viewport when that is more, clamped to the
    /// range. It stops any motion. Returns whether it moved: not when it is at that end
    /// already, nor before the sizes are known.
    pub(super) fn page(&mut self, step: ScrollStep) -> bool {
        if !self.known {
            return false;
        }
        let from = self.offset.clamp(0.0, self.max);
        // The box between the bars is the page: what a bar covers is not read.
        let (lo, hi) = self.visible();
        let span = hi - lo;
        let length = (span - PAGE_OVERLAP).max(span / 2.0);
        let to = match step {
            ScrollStep::Back => from - length,
            ScrollStep::Forward => from + length,
            // A step this view does not know moves nothing.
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

    /// Shows `top..bottom` (dp in the viewport, where the content is painted now) between the
    /// insets with the least move: nothing when it already shows there, its top at the top
    /// inset when it is longer than the box between the insets. Refused while dragging (the
    /// user's scroll wins; the view asks again at the release), before the sizes are known, and
    /// for a rect that is not finite. Returns whether it jumped.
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
