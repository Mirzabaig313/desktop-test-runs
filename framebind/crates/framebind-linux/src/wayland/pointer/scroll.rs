//! Turns a pointer's axis events into [`ScrollInput`]s.
//!
//! - A finger on a touchpad is a gesture: `Begin` and `Update` with the first move, `Update` for
//!   each later frame, and `End` with the velocity when the fingers lift.
//! - Anything else (a wheel, a continuous device, an unnamed source) is one `Step` per frame. The
//!   protocol does not promise that such a scroll is ever stopped, so a gesture might never end.
//!
//! An axis value is positive when the view moves right or down. A `ScrollInput` tells how the
//! content moves, so the sign is flipped. Natural scrolling is applied by the compositor already.

use framebind_core::{ScrollInput, ScrollInputPhase};

use crate::wayland::input::{InputStep, Moment, NO_TIME};

/// Values of `wl_pointer.axis`.
const AXIS_VERTICAL: u32 = 0;
const AXIS_HORIZONTAL: u32 = 1;

/// `wl_pointer.axis_source`: a finger on a touchpad.
const SOURCE_FINGER: u32 = 1;

/// One step of `axis_discrete` as an `axis_value120`.
const DISCRETE_VALUE120: i32 = 120;

/// One wheel notch as an `axis_value120`. High-resolution wheels send parts of it.
pub(crate) const NOTCH_VALUE120: f64 = 120.0;

/// Three lines of 16 dp. The compositor's own value for a notch, 10 to 15, is not a distance to
/// scroll.
pub(crate) const NOTCH_DP: f64 = 48.0;

/// How far back a finger's moves count towards its velocity.
pub(crate) const VELOCITY_WINDOW_MS: u32 = 100;

/// Fingers that did not move for this long before they lifted were at rest.
pub(crate) const FINGER_REST_MS: u32 = 50;

/// Moves within a shorter time than this give no useful velocity.
pub(crate) const MIN_VELOCITY_SPAN_MS: u32 = 5;

/// Enough for the velocity window of a touchpad with 320 moves a second.
pub(crate) const MAX_SCROLL_MOVES: usize = 32;

/// Horizontal first.
const DIRECTIONS: usize = 2;

/// The index of a `wl_pointer.axis`.
fn direction(axis: u32) -> Option<usize> {
    match axis {
        AXIS_HORIZONTAL => Some(0),
        AXIS_VERTICAL => Some(1),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(super) struct AxisTime {
    /// The compositor's time. Only compared with others of the same scroll, so neither its base nor
    /// a late read matters.
    pub(super) stamp_ms: u32,
    /// On the frame clock.
    pub(super) time_ns: i64,
}

#[derive(Clone, Copy, Default)]
pub(super) struct AxisFrame {
    source: Option<u32>,
    /// The sum for each direction, in surface units.
    values: [f64; DIRECTIONS],
    /// The sum for each direction, if the frame has any.
    values120: [Option<i32>; DIRECTIONS],
    stopped: [bool; DIRECTIONS],
    time: Option<AxisTime>,
}

impl AxisFrame {
    pub(super) fn set_source(&mut self, source: u32) {
        self.source = Some(source);
    }

    /// Drops an unknown axis and a value that is not finite.
    pub(super) fn add(&mut self, axis: u32, value: f64, time: AxisTime) {
        let Some(direction) = direction(axis).filter(|_| value.is_finite()) else {
            return;
        };
        self.values[direction] += value;
        self.time = Some(time);
    }

    /// Drops an unknown axis.
    pub(super) fn add_value120(&mut self, axis: u32, value120: i32) {
        if let Some(direction) = direction(axis) {
            let sum = self.values120[direction].unwrap_or(0);
            self.values120[direction] = Some(sum.saturating_add(value120));
        }
    }

    /// Sent instead of `axis_value120` by a seat below version 8.
    pub(super) fn add_discrete(&mut self, axis: u32, steps: i32) {
        self.add_value120(axis, steps.saturating_mul(DISCRETE_VALUE120));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.time.is_none() && self.values120 == [None; DIRECTIONS]
    }

    /// Drops an unknown axis.
    pub(super) fn stop(&mut self, axis: u32, time: AxisTime) {
        if let Some(direction) = direction(axis) {
            self.stopped[direction] = true;
            self.time = Some(time);
        }
    }

    /// How far the content moves, in surface units. A notch comes as both an `axis_value120` and an
    /// axis value, and only the first counts.
    fn moved(&self, direction: usize) -> f64 {
        match self.values120[direction] {
            Some(value120) => -(f64::from(value120) / NOTCH_VALUE120 * NOTCH_DP),
            None => -self.values[direction],
        }
    }

    /// Whether the finger's scroll ends. A stop in one direction beside a move in the other does
    /// not end it.
    fn ends(&self) -> bool {
        let goes_on = (0..DIRECTIONS).any(|d| self.values[d] != 0.0 && !self.stopped[d]);
        self.stopped.contains(&true) && !goes_on
    }
}

/// In physical pixels.
#[derive(Clone, Copy, Default)]
struct ScrollMove {
    stamp_ms: u32,
    delta_px: [f32; DIRECTIONS],
}

/// The last moves of a finger, oldest first.
#[derive(Default)]
struct ScrollMoves {
    moves: [ScrollMove; MAX_SCROLL_MOVES],
    len: usize,
}

impl ScrollMoves {
    /// Replaces the oldest move when full.
    fn push(&mut self, next: ScrollMove) {
        if self.len == MAX_SCROLL_MOVES {
            self.moves.rotate_left(1);
            self.len -= 1;
        }
        self.moves[self.len] = next;
        self.len += 1;
    }

    /// The velocity in px/s at `end_ms`, over the last [`VELOCITY_WINDOW_MS`]. The first move only
    /// starts the clock, because its own duration is unknown. 0 if the fingers rested or the moves
    /// were too close together.
    fn velocity(&self, end_ms: u32) -> [f32; DIRECTIONS] {
        const STILL: [f32; DIRECTIONS] = [0.0; DIRECTIONS];
        let moves = &self.moves[..self.len];
        // A time after the end wraps to a large difference and is left out.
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

#[derive(Default)]
pub(super) struct FingerScroll {
    /// The position of the last input. `None` while no scroll is open.
    at: Option<(f32, f32)>,
    moves: ScrollMoves,
}

impl FingerScroll {
    /// Emits the scroll inputs of one frame.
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

    /// Ends an open scroll without a fling.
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
