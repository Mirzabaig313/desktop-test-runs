//! The pointer over event sequences written by hand after the protocol: presses, the hover they
//! leave, and every way one ends.

use framebind_core::PointerButton;
use framebind_host::host::viewport::Viewport;
use framebind_host::testing::heap;

use super::*;

mod scroll;

/// A window of 800 by 600 at 1.5 px per dp.
const VIEWPORT: Viewport = Viewport {
    width_px: 800,
    height_px: 600,
    scale: 1.5,
};
const NOW: i64 = 5_000_000_000;
const NS_PER_MS: i64 = 1_000_000;
const RELEASED: u32 = 0;
const PRESSED: u32 = 1;

const FRAME: PointerSignal = PointerSignal::Frame;

const fn enter(serial: u32, x: f64, y: f64) -> PointerSignal {
    PointerSignal::Enter { serial, x, y }
}

const fn motion(time_ms: u32, x: f64, y: f64) -> PointerSignal {
    PointerSignal::Motion { time_ms, x, y }
}

const fn button(time_ms: u32, button: u32, state: u32) -> PointerSignal {
    PointerSignal::Button {
        time_ms,
        button,
        state,
    }
}

const fn at(now_ns: i64) -> Moment {
    Moment {
        viewport: VIEWPORT,
        now_ns,
        others_pressed: false,
    }
}

/// The steps of `signals`, all received at `NOW` in one read.
fn steps(pointer: &mut PointerState, signals: &[PointerSignal]) -> Vec<InputStep> {
    steps_at(pointer, &at(NOW), signals)
}

fn steps_at(
    pointer: &mut PointerState,
    moment: &Moment,
    signals: &[PointerSignal],
) -> Vec<InputStep> {
    let mut steps = Vec::new();
    for signal in signals {
        pointer.event(*signal, moment, &mut |step| steps.push(step));
    }
    pointer.settle(&mut |step| steps.push(step));
    steps
}

/// A pointer that entered at (100, 100) and hovers there.
fn inside() -> PointerState {
    let mut pointer = PointerState::default();
    steps(&mut pointer, &[enter(1, 100.0, 100.0), FRAME]);
    pointer
}

/// A pointer whose left button is down at (100, 100).
fn pressed() -> PointerState {
    let mut pointer = inside();
    steps(&mut pointer, &[button(10, BTN_LEFT, PRESSED), FRAME]);
    assert!(pointer.is_pressed());
    pointer
}

fn press(action: i32, button: PointerButton, (x_px, y_px): (f32, f32)) -> InputStep {
    touch(action, button, (x_px, y_px), NOW)
}

fn primary(action: i32, at: (f32, f32)) -> InputStep {
    press(action, PointerButton::Primary, at)
}

fn hovers((x_px, y_px): (f32, f32)) -> InputStep {
    InputStep::Hover {
        x_px,
        y_px,
        time_ns: NOW,
    }
}

const CANCEL: InputStep = InputStep::Cancel {
    pointer: MOUSE_POINTER,
    time_ns: NO_TIME,
};

/// The hover of an enter, which has no time.
fn enters((x_px, y_px): (f32, f32)) -> InputStep {
    InputStep::Hover {
        x_px,
        y_px,
        time_ns: NO_TIME,
    }
}

/// Where (100, 100) is in physical pixels.
const PX: (f32, f32) = (150.0, 150.0);

#[test]
fn an_enter_hovers_at_its_frame() {
    let mut pointer = PointerState::default();
    assert_eq!(steps(&mut pointer, &[enter(1, 100.0, 100.0)]), []);
    assert_eq!(steps(&mut pointer, &[FRAME]), [enters(PX)]);
}

#[test]
fn one_frame_is_one_step() {
    let mut pointer = inside();
    let moves = [motion(10, 1.0, 1.0), motion(11, 2.0, 2.0), FRAME];
    assert_eq!(steps(&mut pointer, &moves), [hovers((3.0, 3.0))]);
    assert_eq!(steps(&mut pointer, &[FRAME]), [], "an empty frame");
}

#[test]
fn a_click_is_a_press_a_release_and_a_hover() {
    let mut pointer = inside();
    assert_eq!(
        steps(&mut pointer, &[button(10, BTN_LEFT, PRESSED), FRAME]),
        [primary(ACTION_DOWN, PX)]
    );
    assert_eq!(
        steps(&mut pointer, &[motion(12, 102.0, 100.0), FRAME]),
        [primary(ACTION_MOVE, (153.0, 150.0))],
        "a pressed pointer does not hover"
    );
    assert_eq!(
        steps(&mut pointer, &[button(14, BTN_LEFT, RELEASED), FRAME]),
        [primary(ACTION_UP, (153.0, 150.0)), hovers((153.0, 150.0))]
    );
}

#[test]
fn a_press_and_a_release_in_one_frame_click() {
    let mut pointer = inside();
    let click = [
        button(10, BTN_LEFT, PRESSED),
        button(10, BTN_LEFT, RELEASED),
        motion(10, 110.0, 100.0),
        FRAME,
    ];
    let px = (165.0, 150.0);
    assert_eq!(
        steps(&mut pointer, &click),
        [
            hovers(px),
            primary(ACTION_DOWN, px),
            primary(ACTION_UP, px),
            hovers(px)
        ],
        "the frame's position comes first"
    );
}

#[test]
fn a_release_outside_the_window_ends_the_hover() {
    let mut pointer = pressed();
    steps(&mut pointer, &[motion(12, -5.0, 100.0), FRAME]);
    assert_eq!(
        steps(&mut pointer, &[button(14, BTN_LEFT, RELEASED), FRAME]),
        [primary(ACTION_UP, (-7.5, 150.0)), InputStep::HoverEnd]
    );
}

#[test]
fn every_button_has_its_name() {
    for (code, expected) in [
        (0x110, Some(PointerButton::Primary)),
        (0x111, Some(PointerButton::Secondary)),
        (0x112, Some(PointerButton::Middle)),
        (0x113, Some(PointerButton::Back)),
        (0x114, Some(PointerButton::Forward)),
        (0x115, Some(PointerButton::Forward)),
        (0x116, Some(PointerButton::Back)),
        (0x10F, None),
        (0x117, None),
        (0, None),
        (u32::MAX, None),
    ] {
        assert_eq!(button_of(code), expected, "{code:#x}");
    }
}

#[test]
fn a_right_button_clicks_at_its_press() {
    let click = [
        press(ACTION_DOWN, PointerButton::Secondary, PX),
        press(ACTION_UP, PointerButton::Secondary, PX),
    ];
    let mut pointer = inside();
    let down = [button(10, BTN_RIGHT, PRESSED), FRAME];
    assert_eq!(steps(&mut pointer, &down), click);
    let up = [
        motion(10, 102.0, 100.0),
        button(10, BTN_RIGHT, RELEASED),
        FRAME,
    ];
    assert_eq!(
        steps(&mut pointer, &up),
        [hovers((153.0, 150.0))],
        "the finger's own release goes nowhere"
    );
    steps(&mut pointer, &[motion(10, 100.0, 100.0), FRAME]);
    assert_eq!(steps(&mut pointer, &down), click, "and the next one clicks");
    assert_eq!(
        steps(&mut pointer, &[PointerSignal::Leave]),
        [InputStep::HoverEnd],
        "nothing is open"
    );
}

#[test]
fn another_button_leaves_the_primary_press() {
    let mut pointer = pressed();
    let back = [
        button(12, BTN_SIDE, PRESSED),
        FRAME,
        motion(13, 102.0, 100.0),
        FRAME,
        button(14, BTN_SIDE, RELEASED),
        FRAME,
    ];
    let moved = (153.0, 150.0);
    assert_eq!(
        steps(&mut pointer, &back),
        [
            press(ACTION_DOWN, PointerButton::Back, PX),
            primary(ACTION_MOVE, moved),
            press(ACTION_UP, PointerButton::Back, moved)
        ]
    );
    assert!(pointer.is_pressed());
}

#[test]
fn only_the_primary_button_stops_the_hover() {
    let mut pointer = inside();
    let drag = [
        button(10, BTN_SIDE, PRESSED),
        FRAME,
        motion(11, 102.0, 100.0),
        FRAME,
    ];
    assert_eq!(
        steps(&mut pointer, &drag),
        [
            press(ACTION_DOWN, PointerButton::Back, PX),
            hovers((153.0, 150.0))
        ]
    );
    assert_eq!(
        steps(&mut pointer, &[PointerSignal::Leave]),
        [CANCEL, InputStep::HoverEnd],
        "its press ends as any"
    );
}

#[test]
fn unknown_buttons_and_states_do_nothing() {
    let mut pointer = inside();
    let bad = [
        button(10, 0x120, PRESSED),
        button(10, BTN_LEFT, 2),
        button(10, BTN_LEFT, u32::MAX),
        button(10, BTN_LEFT, RELEASED),
        FRAME,
    ];
    assert_eq!(steps(&mut pointer, &bad), []);
    assert!(!pointer.is_pressed());
}

#[test]
fn more_buttons_than_a_frame_holds_all_count() {
    let mut pointer = inside();
    let clicks: Vec<_> = (0..MAX_FRAME_BUTTONS as u32 + 2)
        .map(|i| button(10, BTN_LEFT, if i % 2 == 0 { PRESSED } else { RELEASED }))
        .chain([FRAME])
        .collect();
    let steps = steps(&mut pointer, &clicks);
    let ups = steps
        .iter()
        .filter(|step| **step == primary(ACTION_UP, PX))
        .count();
    assert_eq!(ups, MAX_FRAME_BUTTONS / 2 + 1);
    assert!(!pointer.is_pressed());
}

#[test]
fn a_position_that_is_not_finite_is_refused() {
    let mut pointer = inside();
    let bad = [motion(10, f64::NAN, 1.0), motion(11, 1.0, 1e300), FRAME];
    assert_eq!(steps(&mut pointer, &bad), []);
    let click = [button(12, BTN_LEFT, PRESSED), FRAME];
    assert_eq!(
        steps(&mut pointer, &click),
        [primary(ACTION_DOWN, PX)],
        "at the last good position"
    );

    let mut pointer = PointerState::default();
    let nowhere = [enter(1, f64::NAN, 1.0), button(1, BTN_LEFT, PRESSED), FRAME];
    assert_eq!(steps(&mut pointer, &nowhere), [], "no position to press at");
    assert!(!pointer.is_pressed());

    let mut pointer = inside();
    assert_eq!(
        steps(&mut pointer, &nowhere),
        [InputStep::HoverEnd],
        "nor at the one before the enter"
    );
}

#[test]
fn leave_ends_hover() {
    let mut pointer = inside();
    assert_eq!(
        steps(&mut pointer, &[PointerSignal::Leave]),
        [InputStep::HoverEnd],
        "with no frame to wait for"
    );
    let later = [
        motion(10, 1.0, 1.0),
        button(10, BTN_LEFT, PRESSED),
        PointerSignal::AxisStop {
            time_ms: 10,
            axis: 0,
        },
        FRAME,
    ];
    assert_eq!(steps(&mut pointer, &later), [], "nothing until an enter");
}

#[test]
fn a_leave_takes_the_held_button() {
    let mut pointer = pressed();
    assert_eq!(
        steps(&mut pointer, &[PointerSignal::Leave, FRAME]),
        [CANCEL, InputStep::HoverEnd]
    );
    let back = [
        enter(2, 100.0, 100.0),
        FRAME,
        button(20, BTN_LEFT, RELEASED),
        FRAME,
        button(21, BTN_LEFT, PRESSED),
        FRAME,
    ];
    assert_eq!(
        steps(&mut pointer, &back),
        [enters(PX), primary(ACTION_DOWN, PX)],
        "the old release goes nowhere, and the next press is a first one"
    );
}

#[test]
fn an_enter_ends_what_was_open() {
    let mut pointer = pressed();
    assert_eq!(
        steps(&mut pointer, &[enter(2, 100.0, 100.0), FRAME]),
        [CANCEL, InputStep::HoverEnd, enters(PX)]
    );
    assert!(!pointer.is_pressed());
}

#[test]
fn what_came_before_a_leave_counts() {
    let mut pointer = pressed();
    let signals = [button(12, BTN_LEFT, RELEASED), PointerSignal::Leave, FRAME];
    assert_eq!(
        steps(&mut pointer, &signals),
        [primary(ACTION_UP, PX), InputStep::HoverEnd],
        "and the hover it left is over"
    );
}

#[test]
fn an_ended_press_has_no_release() {
    let mut pointer = pressed();
    let mut ended = Vec::new();
    pointer.end(&mut |step| ended.push(step));
    assert_eq!(ended, [CANCEL, InputStep::HoverEnd]);
    let later = [
        button(12, BTN_LEFT, RELEASED),
        FRAME,
        motion(13, 100.0, 100.0),
        FRAME,
    ];
    assert_eq!(
        steps(&mut pointer, &later),
        [hovers(PX)],
        "it hovers again with its next move"
    );
}

#[test]
fn a_press_beside_a_touch_is_a_further_one() {
    let mut pointer = inside();
    let beside = Moment {
        others_pressed: true,
        ..at(NOW)
    };
    assert_eq!(
        steps_at(
            &mut pointer,
            &beside,
            &[button(10, BTN_LEFT, PRESSED), FRAME]
        ),
        [primary(ACTION_POINTER_DOWN, PX)]
    );
}

#[test]
fn events_keep_their_own_times() {
    let mut pointer = pressed();
    let read = at(NOW + 16 * NS_PER_MS);
    let moves = [motion(18, 2.0, 2.0), FRAME, motion(26, 4.0, 4.0), FRAME];
    let moved = |at, time_ns| touch(ACTION_MOVE, PointerButton::Primary, at, time_ns);
    assert_eq!(
        steps_at(&mut pointer, &read, &moves),
        [
            moved((3.0, 3.0), NOW + 8 * NS_PER_MS),
            moved((6.0, 6.0), NOW + 16 * NS_PER_MS)
        ],
        "two frames read at once, and a press keeps every move"
    );
}

#[test]
fn many_motions_in_one_read_are_one_hover() {
    let mut pointer = inside();
    let motions: Vec<_> = (0..16)
        .flat_map(|i| [motion(10 + i, f64::from(i), 1.0), FRAME])
        .collect();
    assert_eq!(steps(&mut pointer, &motions), [hovers((22.5, 1.5))]);
}

#[test]
fn a_waiting_hover_comes_before_the_next_step() {
    let mut pointer = inside();
    let wheel = [
        motion(10, 2.0, 2.0),
        FRAME,
        PointerSignal::AxisDiscrete { axis: 0, steps: 1 },
        FRAME,
        motion(11, 4.0, 4.0),
        FRAME,
        button(11, BTN_LEFT, PRESSED),
        FRAME,
    ];
    let made = steps(&mut pointer, &wheel);
    assert_eq!(made.len(), 4, "{made:?}");
    assert_eq!(made[0], hovers((3.0, 3.0)));
    assert!(matches!(made[1], InputStep::Scroll(_)));
    assert_eq!(
        made[2..],
        [hovers((6.0, 6.0)), primary(ACTION_DOWN, (6.0, 6.0))]
    );
}

#[test]
fn decoding_the_pointer_makes_no_heap_operation() {
    let mut pointer = PointerState::default();
    let signals = [
        enter(1, 1.0, 1.0),
        motion(10, 2.0, 2.0),
        button(10, BTN_LEFT, PRESSED),
        FRAME,
        motion(11, 3.0, 3.0),
        button(11, BTN_LEFT, RELEASED),
        PointerSignal::AxisSource(1),
        PointerSignal::Axis {
            time_ms: 11,
            axis: 0,
            value: 4.0,
        },
        FRAME,
        PointerSignal::AxisStop {
            time_ms: 12,
            axis: 0,
        },
        FRAME,
        PointerSignal::Leave,
    ];
    let mut made = 0;
    let _serial = heap::exclusive();
    let ops = heap::ops_here(|| {
        for signal in signals {
            pointer.event(signal, &at(NOW), &mut |_| made += 1);
        }
    });
    assert_eq!(ops, 0);
    assert_eq!(made, 9, "every kind of step");
}

#[test]
fn a_move_outside_the_window_ends_the_hover() {
    let mut pointer = inside();
    let drag_out = [
        button(10, BTN_SIDE, PRESSED),
        FRAME,
        motion(11, -5.0, 100.0),
        FRAME,
    ];
    assert_eq!(
        steps(&mut pointer, &drag_out),
        [
            press(ACTION_DOWN, PointerButton::Back, PX),
            InputStep::HoverEnd
        ],
        "only another button holds the pointer"
    );
}

#[test]
fn a_press_and_a_leave_in_one_frame_end() {
    let mut pointer = inside();
    let taken = [button(10, BTN_LEFT, PRESSED), PointerSignal::Leave, FRAME];
    assert_eq!(
        steps(&mut pointer, &taken),
        [primary(ACTION_DOWN, PX), CANCEL, InputStep::HoverEnd]
    );
    assert!(!pointer.is_pressed());
}
