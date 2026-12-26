//! Where a spring of the helpers ends.

use framebind_core::SpringConfig;

use super::{DEFAULT_SPRING, stays_within};

#[test]
fn a_spring_closing_in_ends_by_its_distance() {
    // From rest it is never faster than its frequency (20 per second) times its distance.
    assert!(stays_within(DEFAULT_SPRING, -0.9, 17.0, 1.0));
    assert!(!stays_within(DEFAULT_SPRING, -1.1, 17.0, 1.0));
    assert!(stays_within(DEFAULT_SPRING, 0.0, 0.0, 1.0));
}

#[test]
fn a_spring_passing_its_target_has_not_ended() {
    assert!(!stays_within(DEFAULT_SPRING, 0.0, 400.0, 1.0));
    assert!(!stays_within(DEFAULT_SPRING, -0.5, 400.0, 1.0));
    assert!(!stays_within(DEFAULT_SPRING, 0.5, 400.0, 1.0), "leaving");
}

/// Whatever the start, a spring said to stay within 1 stays within 1.
#[test]
fn an_ended_spring_stays_near_its_target() {
    for ratio in [0.2, 0.6, 1.0, 3.0] {
        let config = SpringConfig::new(400.0, ratio);
        for distance in [-0.9, -0.4, 0.0, 0.3, 0.8] {
            for velocity in [-40.0, -18.0, -9.0, 0.0, 5.0, 15.0, 30.0] {
                let ended = stays_within(config, distance, velocity, 1.0);
                let mut state = (distance, velocity);
                for _ in 0..200 {
                    state = config.step(state.0, state.1, 4.0);
                    assert!(
                        !ended || state.0.abs() <= 1.0,
                        "{ratio} {distance} {velocity}"
                    );
                }
            }
        }
    }
}
