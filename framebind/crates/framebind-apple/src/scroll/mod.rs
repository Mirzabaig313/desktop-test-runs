//! One scroll input from the shell, checked and put in the form the core takes: the shell's five
//! phase codes are mapped to [`ScrollInputPhase`] (a cancel is an end with no velocity), and every
//! value must be finite. The sixth code, fingers at rest, is no scroll: [`ScrollArgs::rest`] gives
//! the inputs that stop what glides.

use framebind_core::{ScrollInput, ScrollInputPhase};

use crate::codes::{
    SCROLL_BEGIN, SCROLL_CANCEL, SCROLL_END, SCROLL_STEP, SCROLL_TOUCH_DOWN, SCROLL_UPDATE,
};

/// The values of one `framebind_host_scroll` call, as the shell passed them. Nothing is checked
/// here but what [`ScrollArgs::input`] checks.
#[derive(Clone, Copy)]
pub(crate) struct ScrollArgs {
    pub(crate) phase: i32,
    pub(crate) x_px: f32,
    pub(crate) y_px: f32,
    pub(crate) dx_px: f32,
    pub(crate) dy_px: f32,
    pub(crate) vx: f32,
    pub(crate) vy: f32,
    pub(crate) time_ns: i64,
}

impl ScrollArgs {
    /// The core's input at `time_ns` (the time the host settled on; the shell's own is not
    /// used), or `None` for a phase the shell's header does not name and for any value that is
    /// not finite, whatever the phase: the velocity of a step is 0, so a value that is not a
    /// number is a bug in the shell, not a gesture. A cancel gets a velocity of 0 whatever the
    /// recognizer still held. The core checks the values again once they are in dp.
    pub(crate) fn input(self, time_ns: i64) -> Option<ScrollInput> {
        if !self.is_finite() {
            return None;
        }
        let phase = match self.phase {
            SCROLL_STEP => ScrollInputPhase::Step,
            SCROLL_BEGIN => ScrollInputPhase::Begin,
            SCROLL_UPDATE => ScrollInputPhase::Update,
            SCROLL_END => ScrollInputPhase::End {
                velocity: [self.vx, self.vy],
            },
            SCROLL_CANCEL => ScrollInputPhase::End { velocity: [0.0; 2] },
            _ => return None,
        };
        Some(ScrollInput::new(
            self.x_px, self.y_px, self.dx_px, self.dy_px, time_ns, phase,
        ))
    }

    /// For a `SCROLL_TOUCH_DOWN` whose values are all finite, the app's inputs at `time_ns` that
    /// stop what glides under the pointer, `None` for every other call. Each axis gets a begin,
    /// which stops the scroll view it reaches as a finger does, and an end with no speed, which
    /// lets it go: nothing holds a scroll after them, so fingers that lift need no call. The begin
    /// of the second axis moves by one pixel, which is not applied: a begin that does not move is
    /// a vertical one.
    pub(crate) fn rest(self, time_ns: i64) -> Option<[ScrollInput; 4]> {
        if self.phase != SCROLL_TOUCH_DOWN || !self.is_finite() {
            return None;
        }
        let at = |dx_px, phase| ScrollInput::new(self.x_px, self.y_px, dx_px, 0.0, time_ns, phase);
        let end = ScrollInputPhase::End { velocity: [0.0; 2] };
        Some([
            at(0.0, ScrollInputPhase::Begin),
            at(0.0, end),
            at(1.0, ScrollInputPhase::Begin),
            at(0.0, end),
        ])
    }

    fn is_finite(&self) -> bool {
        [
            self.x_px, self.y_px, self.dx_px, self.dy_px, self.vx, self.vy,
        ]
        .into_iter()
        .all(f32::is_finite)
    }
}

#[cfg(test)]
mod tests;
