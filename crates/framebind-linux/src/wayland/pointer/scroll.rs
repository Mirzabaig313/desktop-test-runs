//! The scrolling of one pointer: a frame's axis events ([`AxisFrame`]) as the app's
//! [`ScrollInput`]s.
//!
//! - **A finger** on a touchpad is a gesture: a `Begin` and an `Update` with the first move (the
//!   `Begin` picks the direction and moves nothing), an `Update` for each later frame, and an
//!   `End` with the measured velocity when the fingers lift (`axis_stop`).
//! - **Everything else** (a wheel, its tilt, a continuous device, an unnamed source) is one `Step`
//!   a frame: the protocol does not promise that such a scroll is ever stopped, and a gesture
//!   with no end would keep the scroll for good.
//!
//! An axis value is positive to the right and down, the way the view moves; a `ScrollInput`'s
//! deltas are the way the content moves, so the sign is turned here, once. The compositor has
//! already applied the user's natural scrolling.

use framebind_core::{ScrollInput, ScrollInputPhase};

use crate::wayland::input::{InputStep, Moment, NO_TIME};

/// `wl_pointer.axis`: the vertical one; the horizontal one is 1.
const AXIS_VERTICAL: u32 = 0;
const AXIS_HORIZONTAL: u32 = 1;

/// `wl_pointer.axis_source`: a finger on a touchpad.
const SOURCE_FINGER: u32 = 1;

/// One step of `axis_discrete` in `axis_value120`.
const DISCRETE_VALUE120: i32 = 120;

/// One notch of a wheel in `axis_value120`. A high-resolution wheel sends parts of it.
pub(crate) const NOTCH_VALUE120: f64 = 120.0;

/// How far one notch scrolls: three lines of 16 dp. The compositor's own value of a notch is
/// 10 to 15, which is not a distance to scroll.
pub(crate) const NOTCH_DP: f64 = 48.0;

/// How far back from the end a finger's moves count towards its velocity.
pub(crate) const VELOCITY_WINDOW_MS: u32 = 100;

/// Fingers that last moved longer than this before they lifted were at rest: no velocity.
pub(crate) const FINGER_REST_MS: u32 = 50;

/// Moves that took less than this together say nothing of a speed: no velocity.
pub(crate) const MIN_VELOCITY_SPAN_MS: u32 = 5;

/// The moves kept for the velocity: the window of a touchpad that sends 320 a second.
pub(crate) const MAX_SCROLL_MOVES: usize = 32;

/// The two directions of a scroll, horizontal first.
const DIRECTIONS: usize = 2;

/// The place of a `wl_pointer.axis` in a pair, or `None` for one the protocol does not name.
fn direction(axis: u32) -> Option<usize> {
    match axis {
        AXIS_HORIZONTAL => Some(0),
        AXIS_VERTICAL => Some(1),
        _ => None,
    }
}

/// When an axis event happened.
#[derive(Clone, Copy)]
pub(super) struct AxisTime {
    /// The compositor's stamp. Two of one scroll are compared with each other only, so their
    /// distance is right whatever the stamps count from and however late they are read.
    pub(super) stamp_ms: u32,
    /// The time on the frame clock.
    pub(super) time_ns: i64,
}

/// The axis events of one frame.
#[derive(Clone, Copy, Default)]
pub(super) struct AxisFrame {
    source: Option<u32>,
    /// The sum of each direction's values, in the surface's units.
    values: [f64; DIRECTIONS],
    /// The sum of each direction's `axis_value120`, when the frame has one.
    values120: [Option<i32>; DIRECTIONS],
    stopped: [bool; DIRECTIONS],
    /// The last event's time.
    time: Option<AxisTime>,
}

impl AxisFrame {
    pub(super) fn set_source(&mut self, source: u32) {
        self.source = Some(source);
    }

    /// A value along `axis`. An unknown axis and a value that is not finite are dropped.
    pub(super) fn add(&mut self, axis: u32, value: f64, time: AxisTime) {
        let Some(direction) = direction(axis).filter(|_| value.is_finite()) else {
            return;
        };
        self.values[direction] += value;
        self.time = Some(time);
    }

    /// A wheel's value along `axis`, 120 a notch. An unknown axis is dropped.
    pub(super) fn add_value120(&mut self, axis: u32, value120: i32) {
        if let Some(direction) = direction(axis) {
            let sum = self.values120[direction].unwrap_or(0);
            self.values120[direction] = Some(sum.saturating_add(value120));
        }
    }

    /// A wheel's whole steps along `axis`, which a seat under version 8 sends in place of
    /// `axis_value120`.
    pub(super) fn add_discrete(&mut self, axis: u32, steps: i32) {
        self.add_value120(axis, steps.saturating_mul(DISCRETE_VALUE120));
    }

    /// Whether the frame has no axis event.
    pub(super) fn is_empty(&self) -> bool {
        self.time.is_none() && self.values120 == [None; DIRECTIONS]
    }

    /// The scrolling along `axis` stopped. An unknown axis is dropped.
    pub(super) fn stop(&mut self, axis: u32, time: AxisTime) {
        if let Some(direction) = direction(axis) {
            self.stopped[direction] = true;
            self.time = Some(time);
        }
    }

    /// How far the content moves along `direction`, in the surface's units. A notch comes as an
    /// `axis_value120` beside its axis value, so only the first counts.
    fn moved(&self, direction: usize) -> f64 {
        match self.values120[direction] {
            Some(value120) => -(f64::from(value120) / NOTCH_VALUE120 * NOTCH_DP),
            None => -self.values[direction],
        }
    }

    /// Whether the frame ends a finger's scroll. A stop beside a move in the other direction
    /// ends that direction only.
    fn ends(&self) -> bool {
        let goes_on = (0..DIRECTIONS).any(|d| self.values[d] != 0.0 && !self.stopped[d]);
        self.stopped.contains(&true) && !goes_on
    }
}

/// One move of a finger's scroll, in physical pixels.
#[derive(Clone, Copy, Default)]
struct ScrollMove {
    stamp_ms: u32,
    delta_px: [f32; DIRECTIONS],
}

/// The last moves of a finger's scroll, oldest first. No heap.
#[derive(Default)]
struct ScrollMoves {
    moves: [ScrollMove; MAX_SCROLL_MOVES],
    len: usize,
}

impl ScrollMoves {
    /// Adds a move; the oldest goes when there is no room.
    fn push(&mut self, next: ScrollMove) {
        if self.len == MAX_SCROLL_MOVES {
            self.moves.rotate_left(1);
            self.len -= 1;
        }
        self.moves[self.len] = next;
        self.len += 1;
    }

    /// The velocity in px/s at `end_ms`: the moves of the last [`VELOCITY_WINDOW_MS`] over the
    /// time they took. The first of them only starts the time, since how long it took is not
    /// known. 0 when the fingers rested, when the moves took less than
    /// [`MIN_VELOCITY_SPAN_MS`], as one alone does, and when the result is not finite.
    fn velocity(&self, end_ms: u32) -> [f32; DIRECTIONS] {
        const STILL: [f32; DIRECTIONS] = [0.0; DIRECTIONS];
        let moves = &self.moves[..self.len];
        // A stamp after the end wraps to a long time before it.
        let recent =
            |window_ms: u32| move |m: &ScrollMove| end_ms.wrapping_sub(m.stamp_ms) <= window_ms;
        let Some(last) = moves.last().filter(|last| recent(FINGER_REST_MS)(last)) else {
            return STILL;
        };
        let mut window = moves.iter().copied().filter(recent(VELOCITY_WINDOW_MS));
        let Some(first) = window.next() else {
            return STILL;
        };
        let span_ms = last.stamp_ms.wrapping_sub(first.stamp_ms);
        if !(MIN_VELOCITY_SPAN_MS..=VELOCITY_WINDOW_MS).contains(&span_ms) {
            return STILL;
        }
        let seconds = f64::from(span_ms) / 1e3;
        let mut moved = [0.0_f64; DIRECTIONS];
        for step in window {
            for (sum, delta_px) in moved.iter_mut().zip(step.delta_px) {
                *sum += f64::from(delta_px);
            }
        }
        let velocity = moved.map(|px| (px / seconds) as f32);
        if velocity.iter().all(|v| v.is_finite()) {
            velocity
        } else {
            STILL
        }
    }
}

/// The finger's scroll that is open, if any.
#[derive(Default)]
pub(super) struct FingerScroll {
    /// Where its last input was; `None` while no scroll is open.
    at: Option<(f32, f32)>,
    moves: ScrollMoves,
}

impl FingerScroll {
    /// Makes the scroll inputs of one frame, with the pointer at `at`. A distance that is not
    /// finite in pixels moves nothing.
    pub(super) fn frame(
        &mut self,
        axes: &AxisFrame,
        at: Option<(f32, f32)>,
        moment: &Moment,
        emit: &mut impl FnMut(InputStep),
    ) {
        let time_ns = axes.time.map_or(moment.now_ns, |time| time.time_ns);
        let stamp_ms = axes.time.map_or(0, |time| time.stamp_ms);
        let dx_px = moment.to_px(axes.moved(0)).unwrap_or(0.0);
        let dy_px = moment.to_px(axes.moved(1)).unwrap_or(0.0);
        if let Some(at) = at.filter(|_| dx_px != 0.0 || dy_px != 0.0) {
            let mut scroll = |phase| emit(scroll(at, [dx_px, dy_px], time_ns, phase));
            if axes.source == Some(SOURCE_FINGER) {
                if self.at.is_none() {
                    self.moves.len = 0;
                    scroll(ScrollInputPhase::Begin);
                }
                scroll(ScrollInputPhase::Update);
                self.at = Some(at);
                self.moves.push(ScrollMove {
                    stamp_ms,
                    delta_px: [dx_px, dy_px],
                });
            } else {
                scroll(ScrollInputPhase::Step);
            }
        }
        if axes.ends() {
            self.end(self.moves.velocity(stamp_ms), time_ns, emit);
        }
    }

    /// Ends an open scroll that has no release: the content stays where it is.
    pub(super) fn cancel(&mut self, emit: &mut impl FnMut(InputStep)) {
        self.end([0.0; DIRECTIONS], NO_TIME, emit);
    }

    fn end(&mut self, velocity: [f32; DIRECTIONS], time_ns: i64, emit: &mut impl FnMut(InputStep)) {
        if let Some(at) = self.at.take() {
            let end = ScrollInputPhase::End { velocity };
            emit(scroll(at, [0.0; DIRECTIONS], time_ns, end));
        }
    }
}

fn scroll(
    (x_px, y_px): (f32, f32),
    [dx_px, dy_px]: [f32; DIRECTIONS],
    time_ns: i64,
    phase: ScrollInputPhase,
) -> InputStep {
    InputStep::Scroll(ScrollInput::new(x_px, y_px, dx_px, dy_px, time_ns, phase))
}
