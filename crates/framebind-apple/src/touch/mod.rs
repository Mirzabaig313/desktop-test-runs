//! One touch from the shell, checked and put in the form the host takes: `framebind_host`'s
//! `PointerSample` carries Android's action and tool type codes, so the shell's three phases and
//! three kinds are mapped to those.

use framebind_host::host::{
    ACTION_DOWN, ACTION_MOVE, ACTION_POINTER_DOWN, ACTION_UP, PointerSample, TOOL_TYPE_FINGER,
    TOOL_TYPE_MOUSE, TOOL_TYPE_STYLUS,
};

use crate::codes::{
    POINTER_MOUSE, POINTER_PEN, POINTER_TOUCH, TOUCH_BEGAN, TOUCH_ENDED, TOUCH_MOVED,
};

/// The values of one `framebind_host_touch` call, as the shell passed them. Nothing is checked
/// yet but what [`TouchArgs::sample`] checks.
#[derive(Clone, Copy)]
pub(crate) struct TouchArgs {
    pub(crate) phase: i32,
    pub(crate) id: i32,
    pub(crate) kind: i32,
    pub(crate) x_px: f32,
    pub(crate) y_px: f32,
    pub(crate) time_ns: i64,
    /// A `TOUCH_BEGAN` while no other touch is down: it starts a gesture and ends any the last
    /// one left open.
    pub(crate) first: bool,
}

impl TouchArgs {
    /// The host's sample, or `None` for a phase or a kind the shell's header does not name, and
    /// for a began or a moved at a position that is not finite: nothing of the host changes then,
    /// not even its last touch time. An ended is taken whatever its position, so a press always
    /// ends (`HostCore::touch` taps only on a finite one). The id is checked by
    /// `HostCore::touch` (above 31 is refused there), and the time is moved forward there.
    pub(crate) fn sample(self) -> Option<PointerSample> {
        let action = match self.phase {
            TOUCH_BEGAN if self.first => ACTION_DOWN,
            TOUCH_BEGAN => ACTION_POINTER_DOWN,
            TOUCH_MOVED => ACTION_MOVE,
            TOUCH_ENDED => ACTION_UP,
            _ => return None,
        };
        if self.phase != TOUCH_ENDED && !(self.x_px.is_finite() && self.y_px.is_finite()) {
            return None;
        }
        let tool_type = match self.kind {
            POINTER_TOUCH => TOOL_TYPE_FINGER,
            POINTER_PEN => TOOL_TYPE_STYLUS,
            POINTER_MOUSE => TOOL_TYPE_MOUSE,
            _ => return None,
        };
        Some(PointerSample::new(
            action,
            self.id,
            tool_type,
            self.x_px,
            self.y_px,
            self.time_ns,
        ))
    }
}

#[cfg(test)]
mod tests;
