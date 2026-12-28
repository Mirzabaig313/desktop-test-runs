//! Decodes `wl_touch`.
//!
//! Events are collected until `wl_touch.frame` and applied in order. A cancel ends every touch at
//! once.
//!
//! The compositor may pick any number as an id, so each touch gets the lowest free place in a
//! table, and the place gives the host's pointer id.

use framebind_core::PointerButton;
use framebind_host::host::{
    ACTION_DOWN, ACTION_MOVE, ACTION_POINTER_DOWN, ACTION_UP, TOOL_TYPE_FINGER,
};

use super::input::{Batch, EventClock, InputStep, MOUSE_POINTER, Moment, NO_TIME};

/// The host has the ids 0 to 31, and the mouse uses the first.
pub(crate) const MAX_TOUCHES: usize = 31;

/// When a frame has more changes, the ones so far are applied early.
pub(crate) const MAX_FRAME_TOUCHES: usize = 32;

/// A `wl_touch` event. Shape and orientation are left out, because the app takes a point.
#[derive(Clone, Copy)]
pub(crate) enum TouchSignal {
    /// The position is in surface units.
    Down {
        time_ms: u32,
        id: i32,
        x: f64,
        y: f64,
    },
    Motion {
        time_ms: u32,
        id: i32,
        x: f64,
        y: f64,
    },
    Up {
        time_ms: u32,
        id: i32,
    },
    Frame,
    Cancel,
}

#[derive(Clone, Copy)]
enum TouchPhase {
    Down,
    Motion,
    Up,
}

#[derive(Clone, Copy)]
struct TouchChange {
    phase: TouchPhase,
    id: i32,
    /// In physical pixels. `None` for an up and for a position that is not finite.
    at: Option<(f32, f32)>,
    time_ns: i64,
}

#[derive(Clone, Copy)]
struct HeldTouch {
    id: i32,
    at: (f32, f32),
}

#[derive(Default)]
pub(crate) struct TouchState {
    clock: EventClock,
    places: [Option<HeldTouch>; MAX_TOUCHES],
    frame: Batch<TouchChange, MAX_FRAME_TOUCHES>,
}

impl TouchState {
    pub(crate) fn is_pressed(&self) -> bool {
        self.places.iter().any(Option::is_some)
    }

    /// Handles one event. Drops positions that are not finite, touches past the table and unknown
    /// ids.
    pub(crate) fn event(
        &mut self,
        signal: TouchSignal,
        moment: &Moment,
        emit: &mut impl FnMut(InputStep),
    ) {
        let (phase, id, time_ms, at) = match signal {
            TouchSignal::Down { time_ms, id, x, y } => {
                (TouchPhase::Down, id, time_ms, moment.position(x, y))
            }
            TouchSignal::Motion { time_ms, id, x, y } => {
                (TouchPhase::Motion, id, time_ms, moment.position(x, y))
            }
            TouchSignal::Up { time_ms, id } => (TouchPhase::Up, id, time_ms, None),
            TouchSignal::Frame => return self.apply_frame(moment, emit),
            TouchSignal::Cancel => return self.end(emit),
        };
        let change = TouchChange {
            phase,
            id,
            at,
            time_ns: self.clock.time_ns(time_ms, moment.now_ns),
        };
        if !self.frame.push(change) {
            self.apply_frame(moment, emit);
            self.frame.push(change);
        }
    }

    /// Cancels every touch and drops the unfinished frame. Later events of those touches are
    /// ignored.
    pub(crate) fn end(&mut self, emit: &mut impl FnMut(InputStep)) {
        self.frame = Batch::default();
        for place in 0..MAX_TOUCHES {
            self.cancel(place, emit);
        }
    }

    fn apply_frame(&mut self, moment: &Moment, emit: &mut impl FnMut(InputStep)) {
        let frame = std::mem::take(&mut self.frame);
        for change in frame.iter() {
            match change.phase {
                TouchPhase::Down => self.down(change, moment, emit),
                TouchPhase::Motion => self.motion(change, emit),
                TouchPhase::Up => self.up(change, emit),
            }
        }
    }

    /// Starts a touch. If its id is down already, the up was lost and that press is cancelled
    /// first. Ends the hover, so nothing stays hovered under a finger.
    fn down(&mut self, change: TouchChange, moment: &Moment, emit: &mut impl FnMut(InputStep)) {
        if let Some(lost) = self.place_of(change.id) {
            self.cancel(lost, emit);
        }
        let alone = !self.is_pressed() && !moment.others_pressed;
        let free = self.places.iter().position(Option::is_none);
        let (Some(at), Some(place)) = (change.at, free) else {
            return;
        };
        self.places[place] = Some(HeldTouch { id: change.id, at });
        // `ACTION_DOWN` resets whatever the app had left open.
        let action = if alone {
            ACTION_DOWN
        } else {
            ACTION_POINTER_DOWN
        };
        emit(InputStep::HoverEnd);
        emit(touch(action, place, at, change.time_ns));
    }

    fn motion(&mut self, change: TouchChange, emit: &mut impl FnMut(InputStep)) {
        let (Some(place), Some(at)) = (self.place_of(change.id), change.at) else {
            return;
        };
        self.places[place] = Some(HeldTouch { id: change.id, at });
        emit(touch(ACTION_MOVE, place, at, change.time_ns));
    }

    fn up(&mut self, change: TouchChange, emit: &mut impl FnMut(InputStep)) {
        let Some(place) = self.place_of(change.id) else {
            return;
        };
        if let Some(held) = self.places[place].take() {
            emit(touch(ACTION_UP, place, held.at, change.time_ns));
        }
    }

    fn cancel(&mut self, place: usize, emit: &mut impl FnMut(InputStep)) {
        if self.places[place].take().is_some() {
            emit(InputStep::Cancel {
                pointer: pointer_id(place),
                time_ns: NO_TIME,
            });
        }
    }

    fn place_of(&self, id: i32) -> Option<usize> {
        self.places
            .iter()
            .position(|place| place.is_some_and(|held| held.id == id))
    }
}

/// Touch ids come after the mouse's.
fn pointer_id(place: usize) -> i32 {
    // Fits: `place` is below `MAX_TOUCHES`.
    MOUSE_POINTER + 1 + place as i32
}

fn touch(action: i32, place: usize, (x_px, y_px): (f32, f32), time_ns: i64) -> InputStep {
    InputStep::Touch {
        action,
        button: PointerButton::Primary,
        pointer: pointer_id(place),
        tool_type: TOOL_TYPE_FINGER,
        x_px,
        y_px,
        time_ns,
    }
}

#[cfg(test)]
mod tests;
