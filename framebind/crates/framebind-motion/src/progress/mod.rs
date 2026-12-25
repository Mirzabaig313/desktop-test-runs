//! The values the helpers move, and the motion they move by: Compose's spring unless the app
//! asks for another one, ended where Compose ends it.

use framebind_core::{Animated, Easing, Memo, Signal, SpringConfig, Tween, effect, spring, tween};

use crate::DEFAULT_MOTION_MS;

/// Compose's spring for a fade and for a size (`spring(stiffness = Spring.StiffnessMediumLow)`,
/// no bounce).
const DEFAULT_SPRING: SpringConfig = SpringConfig::new(400.0, 1.0);

/// Where Compose ends a spring on a fade: within 0.01 of its target
/// (`Spring.DefaultDisplacementThreshold`).
const FADE_END_DISTANCE: f32 = 0.01;

/// How an [`Animated`] value of [`follow`] moves.
#[derive(Clone, Copy)]
pub(crate) enum Motion {
    Tween(Tween),
    Spring(SpringConfig),
}

/// The motion an app's options ask for: a tween once a length or a curve is set, otherwise the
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
        Motion::Tween(Tween::new(duration as f32, easing))
    }
}

/// An animation that runs to 1 while `on` is true and to 0 while it is false. It starts at its
/// end.
pub(crate) fn progress(on: Memo<bool>, motion: Motion, reduce_motion: Signal<bool>) -> Animated {
    let goal = move || if on.get() { 1.0 } else { 0.0 };
    follow(goal, motion, || FADE_END_DISTANCE, reduce_motion)
}

/// An animation that runs to `goal` from where it is, and is there at once while `reduce_motion`
/// is true. A spring ends within `end_distance` of its goal, as Compose's does. Core's spring
/// also waits for a speed under 0.01 per second, which is about 150 ms later and not visible,
/// and a child that is leaving would keep taking taps and the focus for those frames.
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
    // Made after the animation, so in a flush it runs after it took its new target: effects of
    // one round run in the order they were made.
    effect(move || {
        let goal = goal();
        // A change undone before a frame leaves an animation that runs from its end to its end.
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

/// Whether a spring this far from its target and this fast gets no farther than `end` from it any
/// more. A spring that was turned round can pass its target at speed, and that is not its end.
fn stays_within(config: SpringConfig, distance: f32, velocity: f32, end: f32) -> bool {
    // As a distance: how far the speed alone would carry the spring without its damping.
    let carried = velocity / config.angular_frequency();
    // Without a bounce, a spring no faster than this towards its target slows down up to it and
    // does not cross it. In every other case its energy, which only falls, is the bound.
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
