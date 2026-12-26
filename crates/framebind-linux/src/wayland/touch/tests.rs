//! Touches over event sequences written by hand after the protocol.

use framebind_host::host::viewport::Viewport;
use framebind_host::testing::heap;

use super::*;

const NOW: i64 = 5_000_000_000;
const FRAME: TouchSignal = TouchSignal::Frame;

const MOMENT: Moment = Moment {
    viewport: Viewport {
        width_px: 800,
        height_px: 600,
        scale: 2.0,
    },
    now_ns: NOW,
    others_pressed: false,
};

const fn down(id: i32, x: f64) -> TouchSignal {
    TouchSignal::Down {
        time_ms: 10,
        id,
        x,
        y: 50.0,
    }
}

const fn motion(id: i32, x: f64) -> TouchSignal {
    TouchSignal::Motion {
        time_ms: 10,
        id,
        x,
        y: 50.0,
    }
}

const fn up(id: i32) -> TouchSignal {
    TouchSignal::Up { time_ms: 10, id }
}

fn steps(touches: &mut TouchState, signals: &[TouchSignal]) -> Vec<InputStep> {
    let mut steps = Vec::new();
    for signal in signals {
        touches.event(*signal, &MOMENT, &mut |step| steps.push(step));
    }
    steps
}

/// A finger's step as pointer `pointer`, at `x_px`.
fn finger(action: i32, pointer: i32, x_px: f32) -> InputStep {
    InputStep::Touch {
        action,
        button: PointerButton::Primary,
        pointer,
        tool_type: TOOL_TYPE_FINGER,
        x_px,
        y_px: 100.0,
        time_ns: NOW,
    }
}

fn cancel(pointer: i32) -> InputStep {
    InputStep::Cancel {
        pointer,
        time_ns: NO_TIME,
    }
}

const HOVER_END: InputStep = InputStep::HoverEnd;

#[test]
fn a_touch_is_a_press_its_moves_and_a_release() {
    let mut touches = TouchState::default();
    assert_eq!(steps(&mut touches, &[down(7, 10.0)]), [], "its frame");
    assert_eq!(
        steps(&mut touches, &[FRAME]),
        [HOVER_END, finger(ACTION_DOWN, 1, 20.0)]
    );
    assert_eq!(
        steps(&mut touches, &[motion(7, 15.0), FRAME]),
        [finger(ACTION_MOVE, 1, 30.0)]
    );
    assert_eq!(
        steps(&mut touches, &[up(7), FRAME]),
        [finger(ACTION_UP, 1, 30.0)],
        "where it last was"
    );
    assert!(!touches.is_pressed());
}

#[test]
fn a_second_finger_is_a_further_press() {
    let mut touches = TouchState::default();
    assert_eq!(
        steps(
            &mut touches,
            &[down(-3, 10.0), down(i32::MAX, 20.0), FRAME, up(-3), FRAME]
        ),
        [
            HOVER_END,
            finger(ACTION_DOWN, 1, 20.0),
            HOVER_END,
            finger(ACTION_POINTER_DOWN, 2, 40.0),
            finger(ACTION_UP, 1, 20.0)
        ],
        "any number is an id"
    );
    let beside = Moment {
        others_pressed: true,
        ..MOMENT
    };
    let mut touches = TouchState::default();
    let mut made = Vec::new();
    for signal in [down(0, 10.0), FRAME] {
        touches.event(signal, &beside, &mut |step| made.push(step));
    }
    assert_eq!(
        made,
        [HOVER_END, finger(ACTION_POINTER_DOWN, 1, 20.0)],
        "beside a pressed mouse"
    );
}

#[test]
fn pointer_ids_above_31_are_dropped() {
    let mut touches = TouchState::default();
    let mut pointers = Vec::new();
    for id in 0..40 {
        for step in steps(&mut touches, &[down(id, 10.0), FRAME]) {
            if let InputStep::Touch { pointer, .. } = step {
                pointers.push(pointer);
            }
        }
    }
    assert!(pointers.iter().copied().eq(1..=31), "{pointers:?}");
    let late = [motion(35, 15.0), up(35), FRAME];
    assert_eq!(steps(&mut touches, &late), [], "its later events too");
    steps(&mut touches, &[up(4), FRAME]);
    assert_eq!(
        steps(&mut touches, &[down(50, 10.0), FRAME]),
        [HOVER_END, finger(ACTION_POINTER_DOWN, 5, 20.0)],
        "a place that is free again"
    );
}

#[test]
fn a_cancel_ends_every_touch_at_once() {
    let mut touches = TouchState::default();
    steps(&mut touches, &[down(7, 10.0), down(8, 20.0), FRAME]);
    assert_eq!(
        steps(&mut touches, &[up(7), TouchSignal::Cancel]),
        [cancel(1), cancel(2)],
        "an up the cancel came before is no tap"
    );
    assert!(!touches.is_pressed());
    assert_eq!(
        steps(&mut touches, &[motion(7, 11.0), up(8), FRAME]),
        [],
        "nothing of them is left"
    );
    assert_eq!(
        steps(&mut touches, &[down(7, 10.0), FRAME]),
        [HOVER_END, finger(ACTION_DOWN, 1, 20.0)],
        "the next press is a first one"
    );
}

#[test]
fn a_reused_id_ends_the_lost_touch() {
    let mut touches = TouchState::default();
    steps(&mut touches, &[down(7, 10.0), FRAME]);
    assert_eq!(
        steps(&mut touches, &[down(7, 20.0), FRAME]),
        [cancel(1), HOVER_END, finger(ACTION_DOWN, 1, 40.0)]
    );
}

#[test]
fn a_touch_with_no_position_is_refused() {
    let mut touches = TouchState::default();
    let bad = [down(7, f64::NAN), motion(7, 10.0), up(7), FRAME];
    assert_eq!(steps(&mut touches, &bad), []);
    steps(&mut touches, &[down(7, 10.0), FRAME]);
    assert_eq!(steps(&mut touches, &[motion(7, f64::INFINITY), FRAME]), []);
}

#[test]
fn more_changes_than_a_frame_holds_all_count() {
    let mut touches = TouchState::default();
    let signals: Vec<_> = [down(7, 10.0)]
        .into_iter()
        .chain((0..MAX_FRAME_TOUCHES).map(|_| motion(7, 12.0)))
        .chain([up(7), FRAME])
        .collect();
    let steps = steps(&mut touches, &signals);
    assert_eq!(steps.len(), 1 + 1 + MAX_FRAME_TOUCHES + 1);
    assert_eq!(steps.last(), Some(&finger(ACTION_UP, 1, 24.0)));
}

#[test]
fn decoding_a_touch_makes_no_heap_operation() {
    let mut touches = TouchState::default();
    let signals = [down(7, 1.0), FRAME, motion(7, 2.0), FRAME, up(7), FRAME];
    let mut made = 0;
    let _serial = heap::exclusive();
    let ops = heap::ops_here(|| {
        for signal in signals {
            touches.event(signal, &MOMENT, &mut |_| made += 1);
        }
    });
    assert_eq!(ops, 0);
    assert_eq!(made, 4);
}
