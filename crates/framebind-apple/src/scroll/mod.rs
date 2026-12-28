//! One scroll input from the shell in the form the core takes.

use framebind_core::{ScrollInput, ScrollInputPhase};

use crate::codes::{
    SCROLL_BEGIN, SCROLL_CANCEL, SCROLL_END, SCROLL_STEP, SCROLL_TOUCH_DOWN, SCROLL_UPDATE,
};

/// The values of one `framebind_host_scroll` call, unchecked.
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
    /// The core's input at `time_ns`, the time the host settled on. `None` for an unknown phase and
    /// for any value that is not finite, also one the phase does not use. A cancel is an end with
    /// no velocity.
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

    /// For a `SCROLL_TOUCH_DOWN`, the inputs that stop what glides under the pointer. Each axis
    /// gets a begin, which stops the scroll view it reaches, and an end with no speed, so that
    /// nothing holds a scroll afterwards. A begin that does not move counts as vertical, so the one
    /// for the horizontal axis moves by one pixel, which is not applied.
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
