//! The touch screen of a seat over the window (`wl_touch`): what its events become for the app.
//!
//! The events up to a `wl_touch.frame` belong together: they are kept in their order and applied
//! at the frame. A cancel needs no frame and ends every touch of the window at once.
//!
//! A `wl_touch` id is any number the compositor picks, so each touch takes the lowest free place
//! of the table, from its down to its up, and its place says its id for the host
//! (`docs/host-contract.md` §5, duty 4).

use framebind_core::PointerButton;
use framebind_host::host::{
    ACTION_DOWN, ACTION_MOVE, ACTION_POINTER_DOWN, ACTION_UP, TOOL_TYPE_FINGER,
};

use super::input::{Batch, EventClock, InputStep, MOUSE_POINTER, Moment};

/// The most touches down at once: the host's ids are 0 to 31, and the mouse has the first.
pub(crate) const MAX_TOUCHES: usize = 31;

/// The changes one frame holds. A further one first applies what the frame has so far.
pub(crate) const MAX_FRAME_TOUCHES: usize = 32;

/// One `wl_touch` event, as plain numbers. The shape and the orientation of a touch are not
/// here: the app takes a point.
#[derive(Clone, Copy)]
pub(crate) enum TouchSignal {
    /// A touch on the window; its position is in the surface's units.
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

/// What a touch did.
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
    /// Its position in physical pixels; `None` at an up, and for a position that is not finite.
    at: Option<(f32, f32)>,
    time_ns: i64,
}

/// A touch that is down.
#[derive(Clone, Copy)]
struct HeldTouch {
    id: i32,
    at: (f32, f32),
}

/// The touches of the seat on this window.
#[derive(Default)]
pub(crate) struct TouchState {
    clock: EventClock,
    places: [Option<HeldTouch>; MAX_TOUCHES],
    frame: Batch<TouchChange, MAX_FRAME_TOUCHES>,
}

impl TouchState {
    /// Whether a touch is down.
    pub(crate) fn is_pressed(&self) -> bool {
        self.places.iter().any(Option::is_some)
    }

    /// Takes one event and makes its steps. A position that is not finite, a touch past the
    /// table and an id that is not down are dropped. No heap operation.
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
            TouchSignal::Cancel => return self.end(moment.now_ns, emit),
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

    /// Ends every touch with no tap and no fling, and drops what the frame has so far. The later
    /// events of a touch that is still on the screen go nowhere.
    pub(crate) fn end(&mut self, now_ns: i64, emit: &mut impl FnMut(InputStep)) {
        self.frame = Batch::default();
        for place in 0..MAX_TOUCHES {
            self.cancel(place, now_ns, emit);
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

    /// A touch takes a place. One whose id is down already lost its up: that press ends first.
    /// The hover ends, so nothing stays hovered under a finger.
    fn down(&mut self, change: TouchChange, moment: &Moment, emit: &mut impl FnMut(InputStep)) {
        if let Some(lost) = self.place_of(change.id) {
            self.cancel(lost, change.time_ns, emit);
        }
        let alone = !self.is_pressed() && !moment.others_pressed;
        let free = self.places.iter().position(Option::is_none);
        let (Some(at), Some(place)) = (change.at, free) else {
            return;
        };
        self.places[place] = Some(HeldTouch { id: change.id, at });
        // The first press of a gesture ends whatever the app was left with, so it can never
        // block this one.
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

    fn cancel(&mut self, place: usize, time_ns: i64, emit: &mut impl FnMut(InputStep)) {
        if self.places[place].take().is_some() {
            emit(InputStep::Cancel {
                pointer: pointer_id(place),
                time_ns,
            });
        }
    }

    fn place_of(&self, id: i32) -> Option<usize> {
        self.places
            .iter()
            .position(|place| place.is_some_and(|held| held.id == id))
    }
}

/// The host's id of the touch at `place`: the ones after the mouse's.
fn pointer_id(place: usize) -> i32 {
    // `place` is under `MAX_TOUCHES`.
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
