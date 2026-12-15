//! The shell's scroll phases against the core's: each code maps to the one phase the core takes,
//! the velocity travels with an end only, and nothing else is let through.

use framebind_core::ScrollInputPhase;

use super::ScrollArgs;
use crate::codes::{SCROLL_BEGIN, SCROLL_CANCEL, SCROLL_END, SCROLL_STEP, SCROLL_UPDATE};

fn args(phase: i32) -> ScrollArgs {
    ScrollArgs {
        phase,
        x_px: 12.5,
        y_px: 40.25,
        dx_px: -3.0,
        dy_px: 7.5,
        vx: 100.0,
        vy: -2_000.0,
        time_ns: 9_000,
    }
}

#[test]
fn each_code_maps_to_one_phase() {
    for (code, phase) in [
        (SCROLL_STEP, ScrollInputPhase::Step),
        (SCROLL_BEGIN, ScrollInputPhase::Begin),
        (SCROLL_UPDATE, ScrollInputPhase::Update),
        (
            SCROLL_END,
            ScrollInputPhase::End {
                velocity: [100.0, -2_000.0],
            },
        ),
    ] {
        let input = args(code).input(1).expect("a named phase");
        assert_eq!(input.phase, phase, "code {code}");
    }
}

#[test]
fn cancel_maps_to_end_without_velocity() {
    // The shell sends a cancelled or failed recognizer as its own code, whatever velocity the
    // recognizer still holds: the core gets an end that flings nothing.
    let input = args(SCROLL_CANCEL).input(1).expect("a named phase");
    assert_eq!(input.phase, ScrollInputPhase::End { velocity: [0.0; 2] });
    let end = args(SCROLL_END).input(1).expect("a named phase");
    assert_ne!(end.phase, input.phase, "an end keeps its velocity");
}

#[test]
fn the_values_pass_through_unchanged() {
    let input = args(SCROLL_UPDATE).input(77).expect("a named phase");
    assert_eq!(
        (
            input.x_px,
            input.y_px,
            input.dx_px,
            input.dy_px,
            input.time_ns
        ),
        (12.5, 40.25, -3.0, 7.5, 77),
        "the time is the one the host settled on, not the shell's"
    );
}

#[test]
fn unnamed_codes_give_nothing() {
    for code in [-1, 5, 6, 99, i32::MIN, i32::MAX] {
        assert!(args(code).input(1).is_none(), "code {code}");
    }
}

#[test]
fn a_value_that_is_not_finite_gives_nothing() {
    for code in [
        SCROLL_STEP,
        SCROLL_BEGIN,
        SCROLL_UPDATE,
        SCROLL_END,
        SCROLL_CANCEL,
    ] {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for slot in 0..6 {
                let mut a = args(code);
                *[
                    &mut a.x_px,
                    &mut a.y_px,
                    &mut a.dx_px,
                    &mut a.dy_px,
                    &mut a.vx,
                    &mut a.vy,
                ][slot] = bad;
                assert!(a.input(1).is_none(), "code {code}, value {slot}, {bad}");
            }
        }
    }
}
