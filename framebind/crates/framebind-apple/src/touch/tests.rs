//! The shell's codes against the host's: each phase and kind maps to the one action and tool
//! type the host takes, and nothing else is let through.

use framebind_host::host::{
    ACTION_DOWN, ACTION_MOVE, ACTION_POINTER_DOWN, ACTION_UP, TOOL_TYPE_FINGER, TOOL_TYPE_MOUSE,
    TOOL_TYPE_STYLUS,
};

use super::TouchArgs;
use crate::codes::{
    POINTER_MOUSE, POINTER_PEN, POINTER_TOUCH, TOUCH_BEGAN, TOUCH_ENDED, TOUCH_MOVED,
};

fn args(phase: i32, kind: i32, first: bool) -> TouchArgs {
    TouchArgs {
        phase,
        id: 3,
        kind,
        x_px: 12.5,
        y_px: 40.25,
        time_ns: 7_000,
        first,
    }
}

#[test]
fn each_phase_maps_to_one_action() {
    for (phase, first, action) in [
        (TOUCH_BEGAN, true, ACTION_DOWN),
        (TOUCH_BEGAN, false, ACTION_POINTER_DOWN),
        (TOUCH_MOVED, true, ACTION_MOVE),
        (TOUCH_MOVED, false, ACTION_MOVE),
        (TOUCH_ENDED, true, ACTION_UP),
        (TOUCH_ENDED, false, ACTION_UP),
    ] {
        let sample = args(phase, POINTER_MOUSE, first)
            .sample()
            .expect("a named phase");
        assert_eq!(sample.action, action, "phase {phase}, first {first}");
    }
}

#[test]
fn each_kind_maps_to_one_tool_type() {
    for (kind, tool_type) in [
        (POINTER_TOUCH, TOOL_TYPE_FINGER),
        (POINTER_PEN, TOOL_TYPE_STYLUS),
        (POINTER_MOUSE, TOOL_TYPE_MOUSE),
    ] {
        let sample = args(TOUCH_MOVED, kind, false)
            .sample()
            .expect("a named kind");
        assert_eq!(sample.tool_type, tool_type, "kind {kind}");
    }
}

#[test]
fn the_other_values_pass_through_unchanged() {
    let sample = args(TOUCH_MOVED, POINTER_PEN, false)
        .sample()
        .expect("a sample");
    assert_eq!(sample.pointer, 3);
    assert_eq!((sample.x, sample.y), (12.5, 40.25));
    assert_eq!(sample.time_ns, 7_000);
    assert_eq!(sample.flags, 0, "the shell sets no obscured flag");
}

#[test]
fn unnamed_phases_and_kinds_give_nothing() {
    for phase in [-1, 3, 9, i32::MAX, i32::MIN] {
        assert!(args(phase, POINTER_MOUSE, true).sample().is_none());
    }
    for kind in [-1, 3, 9, i32::MAX, i32::MIN] {
        assert!(args(TOUCH_BEGAN, kind, true).sample().is_none());
    }
}

#[test]
fn only_an_ended_is_taken_at_a_position_that_is_not_finite() {
    for (x_px, y_px) in [
        (f32::NAN, 1.0),
        (1.0, f32::NAN),
        (f32::INFINITY, 1.0),
        (1.0, f32::NEG_INFINITY),
    ] {
        for phase in [TOUCH_BEGAN, TOUCH_MOVED] {
            let touch = TouchArgs {
                x_px,
                y_px,
                ..args(phase, POINTER_MOUSE, true)
            };
            assert!(touch.sample().is_none(), "phase {phase}");
        }
        let ended = TouchArgs {
            x_px,
            y_px,
            ..args(TOUCH_ENDED, POINTER_MOUSE, false)
        };
        assert!(ended.sample().is_some(), "an ended always goes through");
    }
}
