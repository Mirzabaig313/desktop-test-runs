//! When a spring counts as at rest, and the one step of a spring towards a target that tests
//! for it: the navigator, the scroll view's bounce, the swipe row, the snackbar and the
//! dialog's island motion all use it.

use framebind_core::SpringConfig;

/// A spring is at its end once it is closer than this many physical pixels and moves less than
/// this many in one frame: nothing the eye or the screen can tell from the end is left.
pub(crate) const SETTLE_PX: f32 = 0.5;

/// The frame, in ms, a [`RestFrame`] judges by until it has seen a frame of its own: a 60 Hz
/// display's.
const FIRST_FRAME_MS: f32 = 1_000.0 / 60.0;

/// Whether a spring `displacement_px` from its target, moving at `speed_px_per_s`, is at rest:
/// under [`SETTLE_PX`] from the target, and a frame of `dt_ms` moves it by less than
/// [`SETTLE_PX`] at that speed. The frame's length is the display's, so the rule follows its
/// refresh rate; a `dt_ms` of 0 judges by the distance alone.
pub(crate) fn is_settled_px(displacement_px: f32, speed_px_per_s: f32, dt_ms: f32) -> bool {
    let moves_px_per_frame = speed_px_per_s.abs() * dt_ms / 1_000.0;
    displacement_px.abs() < SETTLE_PX && moves_px_per_frame < SETTLE_PX
}

/// `scale`, the physical pixels per dp, or 1 when it is not finite or not above 0: the rule of
/// `Env::scale`, for a scale that did not come from it.
pub(crate) fn valid_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// The length of the frame that a spring's rest is judged by.
///
/// A ticker's first call after a start gets the time since the start, which can be a
/// millisecond, not a display frame: a spring with real speed would then look slow and snap
/// to its target. The frame is the longer of this call's and the one before it, so a short
/// first call is judged by the display's frame the previous motion ran at (a 60 Hz one before
/// any).
#[derive(Clone, Copy, Debug)]
pub(crate) struct RestFrame {
    previous_ms: f32,
}

impl RestFrame {
    pub(crate) const fn new() -> RestFrame {
        RestFrame {
            previous_ms: FIRST_FRAME_MS,
        }
    }

    /// The frame, in ms, to judge the step of a call that got `dt_ms` by.
    pub(crate) fn judge_by(&mut self, dt_ms: f32) -> f32 {
        let dt_ms = if dt_ms.is_finite() {
            dt_ms.max(0.0)
        } else {
            0.0
        };
        let frame = dt_ms.max(self.previous_ms);
        self.previous_ms = dt_ms;
        frame
    }
}

/// Springs `x` (velocity `v` in units of `x` per second) towards `target` by `step_ms`, and
/// returns whether it still moves. `x` is in dp, or for the dialog's island the progress from 0
/// to 1; `scale` is the physical pixels per unit of `x`: per dp, or the island's whole travel.
///
/// It is at rest, and snaps to `target` with no speed, once [`is_settled_px`] says so over
/// `rest_ms`, the frame (see [`RestFrame`]; the same as `step_ms` when a step is a whole frame),
/// and it is not about to move further out than half a pixel: a spring that moves away from its
/// target peaks `|v| / (ω·e)` beyond where it is (the bound for a critically damped spring), and
/// is not at rest until that is under half a pixel too.
pub(crate) fn spring_toward(
    config: SpringConfig,
    x: &mut f32,
    v: &mut f32,
    target: f32,
    (step_ms, rest_ms): (f32, f32),
    scale: f32,
) -> bool {
    if *x == target && *v == 0.0 {
        return false;
    }
    let (d, nv) = config.step(*x - target, *v, step_ms);
    if is_at_rest(config, d, nv, rest_ms, scale) {
        *x = target;
        *v = 0.0;
        false
    } else {
        *x = target + d;
        *v = nv;
        true
    }
}

fn is_at_rest(config: SpringConfig, d: f32, v: f32, rest_ms: f32, scale: f32) -> bool {
    let (d_px, v_px) = (d * scale, v * scale);
    let moving_away = v != 0.0 && d * v >= 0.0;
    let peak_px = if moving_away {
        d_px.abs() + v_px.abs() / (config.angular_frequency() * std::f32::consts::E)
    } else {
        0.0
    };
    is_settled_px(d_px, v_px, rest_ms) && peak_px < SETTLE_PX
}

#[cfg(test)]
mod tests;
