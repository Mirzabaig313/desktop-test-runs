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

use crate::wayland::input::{InputStep, Moment};

/// `wl_pointer.axis`: the vertical one; the horizontal one is 1.
const AXIS_VERTICAL: u32 = 0;
const AXIS_HORIZONTAL: u32 = 1;

/// `wl_pointer.axis_source`: a finger on a touchpad.
const SOURCE_FINGER: u32 = 1;

/// One notch of a wheel in `axis_value120`. A high-resolution wheel sends parts of it.
pub(crate) const NOTCH_VALUE120: f64 = 120.0;

/// How far one notch scrolls: three lines of 16 dp. The compositor's own value of a notch is
/// 10 to 15, which is not a distance to scroll.
pub(crate) const NOTCH_DP: f64 = 48.0;

/// How far back from the end a finger's moves count towards its velocity.
pub(crate) const VELOCITY_WINDOW_NS: i64 = 100_000_000;

/// Fingers that last moved longer than this before they lifted were at rest: no velocity.
pub(crate) const FINGER_REST_NS: i64 = 50_000_000;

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

/// The axis events of one frame.
#[derive(Clone, Copy, Default)]
pub(super) struct AxisFrame {
    source: Option<u32>,
    /// The sum of each direction's values, in the surface's units.
    values: [f64; DIRECTIONS],
    /// The sum of each direction's `axis_value120`, when the frame has one.
    values120: [Option<i32>; DIRECTIONS],
    stopped: [bool; DIRECTIONS],
    /// The last event's time on the frame clock.
    time_ns: Option<i64>,
}

impl AxisFrame {
    pub(super) fn set_source(&mut self, source: u32) {
        self.source = Some(source);
    }

    /// A value along `axis`. An unknown axis and a value that is not finite are dropped.
    pub(super) fn add(&mut self, axis: u32, value: f64, time_ns: i64) {
        let Some(direction) = direction(axis).filter(|_| value.is_finite()) else {
            return;
        };
        self.values[direction] += value;
        self.time_ns = Some(time_ns);
    }

    /// A wheel's value along `axis`, 120 a notch. An unknown axis is dropped.
    pub(super) fn add_value120(&mut self, axis: u32, value120: i32) {
        if let Some(direction) = direction(axis) {
            let sum = self.values120[direction].unwrap_or(0);
            self.values120[direction] = Some(sum.saturating_add(value120));
        }
    }

    /// The scrolling along `axis` stopped. An unknown axis is dropped.
    pub(super) fn stop(&mut self, axis: u32, time_ns: i64) {
        if let Some(direction) = direction(axis) {
            self.stopped[direction] = true;
            self.time_ns = Some(time_ns);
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
    time_ns: i64,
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

    /// The velocity in px/s at `end_ns`: the moves of the last [`VELOCITY_WINDOW_NS`] over the
    /// time they took. The first of them only starts the time, since how long it took is not
    /// known. 0 when the fingers rested, with fewer than two moves in the window, when they all
    /// have one time, and when the result is not finite.
    fn velocity(&self, end_ns: i64) -> [f32; DIRECTIONS] {
        const STILL: [f32; DIRECTIONS] = [0.0; DIRECTIONS];
        let moves = &self.moves[..self.len];
        let recent = |window_ns: i64| {
            move |m: &ScrollMove| (0..=window_ns).contains(&end_ns.saturating_sub(m.time_ns))
        };
        let Some(last) = moves.last().filter(|last| recent(FINGER_REST_NS)(last)) else {
            return STILL;
        };
        let mut window = moves.iter().copied().filter(recent(VELOCITY_WINDOW_NS));
        let Some(first) = window.next() else {
            return STILL;
        };
        let seconds = (last.time_ns - first.time_ns) as f64 / 1e9;
        if seconds <= 0.0 {
            return STILL;
        }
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
        let time_ns = axes.time_ns.unwrap_or(moment.now_ns);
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
                    time_ns,
                    delta_px: [dx_px, dy_px],
                });
            } else {
                scroll(ScrollInputPhase::Step);
            }
        }
        if axes.ends() {
            self.end(self.moves.velocity(time_ns), time_ns, emit);
        }
    }

    /// Ends an open scroll that has no release: the content stays where it is.
    pub(super) fn cancel(&mut self, now_ns: i64, emit: &mut impl FnMut(InputStep)) {
        self.end([0.0; DIRECTIONS], now_ns, emit);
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
