//! The animations behind the helpers, with Compose's springs and end thresholds.

use framebind_core::{Animated, Easing, Memo, Signal, SpringConfig, Tween, effect, spring, tween};

use crate::DEFAULT_MOTION_MS;

/// Compose's `spring(stiffness = Spring.StiffnessMediumLow)`.
const DEFAULT_SPRING: SpringConfig = SpringConfig::new(400.0, 1.0);

/// Compose ends a fade this close to its target (`Spring.DefaultDisplacementThreshold`).
const FADE_END_DISTANCE: f32 = 0.01;

/// How the value of [`follow`] moves.
#[derive(Clone, Copy)]
pub(crate) enum Motion {
    Tween(Tween),
    Spring(SpringConfig),
}

/// The motion set by an app's options: a tween once a duration or an easing is set, otherwise the
/// spring.
#[derive(Clone, Copy)]
pub(crate) struct Timing {
    spring: SpringConfig,
    duration_ms: Option<u32>,
    easing: Option<Easing>,
}

impl Timing {
    pub(crate) const DEFAULT: Timing = Timing::spring(DEFAULT_SPRING);

    pub(crate) const fn spring(config: SpringConfig) -> Timing {
        Timing {
            spring: config,
            duration_ms: None,
            easing: None,
        }
    }

    pub(crate) fn set_duration_ms(&mut self, duration_ms: u32) {
        self.duration_ms = Some(duration_ms);
    }

    pub(crate) fn set_easing(&mut self, easing: Easing) {
        self.easing = Some(easing);
    }

    pub(crate) fn motion(self) -> Motion {
        if self.duration_ms.is_none() && self.easing.is_none() {
            return Motion::Spring(self.spring);
        }
        let duration = self.duration_ms.unwrap_or(DEFAULT_MOTION_MS);
        let easing = self.easing.unwrap_or(Easing::FastOutSlowIn);
        Motion::Tween(Tween::new(duration, easing))
    }
}

/// Animates to 1 while `on` is true and to 0 while it is false. Starts at its end.
pub(crate) fn progress(on: Memo<bool>, motion: Motion, reduce_motion: Signal<bool>) -> Animated {
    let goal = move || if on.get() { 1.0 } else { 0.0 };
    follow(goal, motion, || FADE_END_DISTANCE, reduce_motion)
}

/// Animates to `goal`, or jumps there while `reduce_motion` is true.
///
/// A spring ends within `end_distance` of its goal, as in Compose. Core's spring also waits until
/// it is slow, about 150 ms more, during which a leaving child would still take taps and focus.
pub(crate) fn follow(
    goal: impl Fn() -> f32 + Copy + 'static,
    motion: Motion,
    end_distance: impl Fn() -> f32 + 'static,
    reduce_motion: Signal<bool>,
) -> Animated {
    let at = match motion {
        Motion::Tween(motion) => tween(goal, motion),
        Motion::Spring(motion) => spring(goal, motion),
    };
    // Effects run in the order they were made. This one must see the animation's new target.
    effect(move || {
        let goal = goal();
        // A change undone before a frame leaves an animation with no distance to cover.
        if reduce_motion.get() || at.get_untracked() == goal {
            at.snap_to_target();
        }
    });
    if let Motion::Spring(config) = motion {
        effect(move || {
            let distance = at.get() - goal();
            if stays_within(config, distance, at.velocity(), end_distance()) {
                at.snap_to_target();
            }
        });
    }
    at
}

/// Whether a spring at this distance and speed stays within `end` of its target from now on. One
/// that passes its target at speed does not.
fn stays_within(config: SpringConfig, distance: f32, velocity: f32, end: f32) -> bool {
    // How far the speed alone would carry the spring without damping.
    let carried = velocity / config.angular_frequency();
    // A spring without a bounce that is no faster than this approaches its target and does not
    // cross it. Any other is bounded by its energy, which only falls.
    let closes_in = config.damping_ratio >= 1.0
        && distance * velocity <= 0.0
        && carried.abs() <= distance.abs();
    let farthest = if closes_in {
        distance.abs()
    } else {
        distance.hypot(carried)
    };
    farthest < end
}

#[cfg(test)]
mod tests;
