//! When a spring counts as at rest, and the step of a spring that tests for it.

use framebind_core::SpringConfig;

/// A spring is at rest when it is closer to its target than this, in physical pixels, and moves
/// less than this in a frame.
pub(crate) const SETTLE_PX: f32 = 0.5;

/// A 60 Hz frame, until a [`RestFrame`] has seen one of its own.
const FIRST_FRAME_MS: f32 = 1_000.0 / 60.0;

/// Whether a spring this far from its target at this speed is at rest (see [`SETTLE_PX`]). A
/// `dt_ms` of 0 looks at the distance only.
pub(crate) fn is_settled_px(displacement_px: f32, speed_px_per_s: f32, dt_ms: f32) -> bool {
    let moves_px_per_frame = speed_px_per_s.abs() * dt_ms / 1_000.0;
    displacement_px.abs() < SETTLE_PX && moves_px_per_frame < SETTLE_PX
}

/// `scale`, or 1 if it is not finite and positive, as `Env::scale` does.
pub(crate) fn valid_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// The frame length by which a spring's rest is judged.
///
/// A ticker's first call can come 1 ms after its start. A fast spring would seem slow in it and
/// snap to its target. So the longer of the last two calls counts.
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

    /// The frame length, in ms, for a call that got `dt_ms`.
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

/// Springs `x` towards `target` by `step_ms` and returns whether it still moves. `v` is in units of
/// `x` per second, and `scale` is the number of physical pixels per unit of `x`.
///
/// It snaps to `target` once it is at rest over `rest_ms` ([`RestFrame`], or the step itself if
/// that is a whole frame) and will not leave the target by half a pixel again. A critically damped
/// spring that moves away peaks `|v| / (ω·e)` further out.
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
