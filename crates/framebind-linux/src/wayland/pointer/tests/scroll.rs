//! The wheel and the touchpad over event sequences written by hand after the protocol.

use framebind_core::{ScrollInput, ScrollInputPhase};

use super::super::scroll::{
    FINGER_REST_MS, MAX_SCROLL_MOVES, NOTCH_DP, NOTCH_VALUE120, VELOCITY_WINDOW_MS,
};
use super::*;

const VERTICAL: u32 = 0;
const HORIZONTAL: u32 = 1;
const WHEEL: PointerSignal = PointerSignal::AxisSource(0);
const FINGER: PointerSignal = PointerSignal::AxisSource(1);
const CONTINUOUS: PointerSignal = PointerSignal::AxisSource(2);
const WHEEL_TILT: PointerSignal = PointerSignal::AxisSource(3);

/// One notch in physical pixels.
const NOTCH_PX: f32 = NOTCH_DP as f32 * VIEWPORT.scale;

const fn axis(time_ms: u32, axis: u32, value: f64) -> PointerSignal {
    PointerSignal::Axis {
        time_ms,
        axis,
        value,
    }
}

const fn value120(axis: u32, value120: i32) -> PointerSignal {
    PointerSignal::AxisValue120 { axis, value120 }
}

const fn stop(time_ms: u32, axis: u32) -> PointerSignal {
    PointerSignal::AxisStop { time_ms, axis }
}

/// The scroll inputs of `signals`. Nothing else comes of them.
fn scrolls(pointer: &mut PointerState, signals: &[PointerSignal]) -> Vec<ScrollInput> {
    scrolls_at(pointer, NOW, signals)
}

fn scrolls_at(
    pointer: &mut PointerState,
    now_ns: i64,
    signals: &[PointerSignal],
) -> Vec<ScrollInput> {
    steps_at(pointer, &at(now_ns), signals)
        .into_iter()
        .map(|step| match step {
            InputStep::Scroll(input) => input,
            other => panic!("not a scroll: {other:?}"),
        })
        .collect()
}

fn input(dx_px: f32, dy_px: f32, phase: ScrollInputPhase) -> ScrollInput {
    ScrollInput::new(PX.0, PX.1, dx_px, dy_px, NOW, phase)
}

fn step(dx_px: f32, dy_px: f32) -> ScrollInput {
    input(dx_px, dy_px, ScrollInputPhase::Step)
}

/// The velocity of the one end in `inputs`, which is the last of them.
fn end_velocity(inputs: &[ScrollInput]) -> [f32; 2] {
    match inputs.last().map(|input| input.phase) {
        Some(ScrollInputPhase::End { velocity }) => velocity,
        other => panic!("no end: {other:?}"),
    }
}

/// A finger's moves down, one every `every_ms` from 1,000 ms on, each its own frame, read when
/// they happen; then the stop `rest_ms` after the last.
fn finger_scroll(values: &[f64], every_ms: u32, rest_ms: u32) -> Vec<ScrollInput> {
    let mut pointer = inside();
    let mut inputs = Vec::new();
    let mut time_ms = 1_000;
    let read = |time_ms: u32| NOW + i64::from(time_ms - 1_000) * NS_PER_MS;
    for value in values {
        let frame = [FINGER, axis(time_ms, VERTICAL, *value), FRAME];
        inputs.extend(scrolls_at(&mut pointer, read(time_ms), &frame));
        time_ms += every_ms;
    }
    let lift_ms = time_ms - every_ms + rest_ms;
    let lift = [FINGER, stop(lift_ms, VERTICAL), FRAME];
    inputs.extend(scrolls_at(&mut pointer, read(lift_ms), &lift));
    inputs
}

#[test]
fn a_finger_scroll_is_begin_updates_and_end() {
    let mut pointer = inside();
    assert_eq!(
        scrolls(
            &mut pointer,
            &[
                FINGER,
                axis(10, VERTICAL, 4.0),
                axis(10, HORIZONTAL, 2.0),
                FRAME
            ]
        ),
        [
            input(-3.0, -6.0, ScrollInputPhase::Begin),
            input(-3.0, -6.0, ScrollInputPhase::Update)
        ],
        "scrolling down and right moves the content up and left"
    );
    assert_eq!(
        scrolls(&mut pointer, &[FINGER, axis(10, VERTICAL, -2.0), FRAME]),
        [input(0.0, 3.0, ScrollInputPhase::Update)]
    );
    let lift = [FINGER, stop(10, VERTICAL), stop(10, HORIZONTAL), FRAME];
    let still = ScrollInputPhase::End { velocity: [0.0; 2] };
    assert_eq!(scrolls(&mut pointer, &lift), [input(0.0, 0.0, still)]);
    assert_eq!(scrolls(&mut pointer, &lift), [], "one end");
    let again = scrolls(&mut pointer, &[FINGER, axis(10, VERTICAL, 4.0), FRAME]);
    assert_eq!(again[0].phase, ScrollInputPhase::Begin);
}

#[test]
fn a_begin_waits_for_a_move() {
    let mut pointer = inside();
    let still = [
        FINGER,
        axis(10, VERTICAL, 0.0),
        FRAME,
        stop(11, VERTICAL),
        FRAME,
    ];
    assert_eq!(scrolls(&mut pointer, &still), [], "nothing began or ended");
}

#[test]
fn a_stop_beside_a_move_goes_on() {
    let mut pointer = inside();
    scrolls(&mut pointer, &[FINGER, axis(10, VERTICAL, 4.0), FRAME]);
    let turn = [FINGER, axis(10, HORIZONTAL, 2.0), stop(10, VERTICAL), FRAME];
    assert_eq!(
        scrolls(&mut pointer, &turn),
        [input(-3.0, 0.0, ScrollInputPhase::Update)],
        "only the vertical direction stopped"
    );
    assert_eq!(
        scrolls(&mut pointer, &[FINGER, stop(10, HORIZONTAL), FRAME]).len(),
        1
    );
}

#[test]
fn the_end_carries_the_measured_velocity() {
    // 10 units every 10 ms down: 1,000 units/s, 1,500 px/s, the content moving up.
    let inputs = finger_scroll(&[10.0; 8], 10, 5);
    assert_eq!(end_velocity(&inputs), [0.0, -1_500.0]);
}

#[test]
fn only_the_last_moves_give_the_velocity() {
    // Slow for a while, then fast for longer than the window.
    let values: Vec<f64> = [1.0; 10].into_iter().chain([20.0; 12]).collect();
    let inputs = finger_scroll(&values, 10, 0);
    assert_eq!(end_velocity(&inputs), [0.0, -3_000.0]);
    const { assert!(12 * 10 > VELOCITY_WINDOW_MS) };
}

#[test]
fn a_fast_touchpad_fills_the_table() {
    let inputs = finger_scroll(&vec![1.0; 3 * MAX_SCROLL_MOVES], 1, 0);
    assert_eq!(
        end_velocity(&inputs),
        [0.0, -1_500.0],
        "over the moves kept"
    );
}

#[test]
fn rested_fingers_end_with_no_velocity() {
    let lifted = finger_scroll(&[10.0; 8], 10, FINGER_REST_MS);
    assert_eq!(end_velocity(&lifted)[1], -1_500.0);
    let rested = finger_scroll(&[10.0; 8], 10, FINGER_REST_MS + 1);
    assert_eq!(end_velocity(&rested), [0.0; 2]);
    let one = finger_scroll(&[10.0], 10, 0);
    assert_eq!(end_velocity(&one), [0.0; 2], "one move has no speed");
}

#[test]
fn a_wheel_notch_is_one_step() {
    let mut pointer = inside();
    let notch = [
        WHEEL,
        value120(VERTICAL, NOTCH_VALUE120 as i32),
        axis(10, VERTICAL, 15.0),
        FRAME,
    ];
    assert_eq!(scrolls(&mut pointer, &notch), [step(0.0, -NOTCH_PX)]);
    assert_eq!(
        scrolls(&mut pointer, &[WHEEL, stop(11, VERTICAL), FRAME]),
        [],
        "a wheel's stop ends nothing"
    );
    let tilt = [
        value120(HORIZONTAL, -120),
        axis(12, HORIZONTAL, -15.0),
        WHEEL_TILT,
        FRAME,
    ];
    assert_eq!(scrolls(&mut pointer, &tilt), [step(NOTCH_PX, 0.0)]);
}

#[test]
fn an_older_wheels_steps_are_notches() {
    let mut pointer = inside();
    let steps = |axis, steps| PointerSignal::AxisDiscrete { axis, steps };
    let two = [WHEEL, steps(VERTICAL, -2), axis(10, VERTICAL, -20.0), FRAME];
    assert_eq!(scrolls(&mut pointer, &two), [step(0.0, 2.0 * NOTCH_PX)]);
    let most = [WHEEL, steps(VERTICAL, i32::MAX), FRAME];
    assert!(scrolls(&mut pointer, &most)[0].dy_px.is_finite());
}

#[test]
fn a_high_resolution_wheel_sums_to_notches() {
    let mut pointer = inside();
    let mut moved_px = 0.0;
    for _ in 0..8 {
        let part = [
            WHEEL,
            value120(VERTICAL, -30),
            axis(10, VERTICAL, -3.75),
            FRAME,
        ];
        let inputs = scrolls(&mut pointer, &part);
        assert_eq!(inputs.len(), 1, "each part moves at once");
        moved_px += inputs[0].dy_px;
    }
    assert_eq!(moved_px, 2.0 * NOTCH_PX);
}

#[test]
fn a_scroll_with_no_promised_end_is_steps() {
    let mut pointer = inside();
    for source in [Some(CONTINUOUS), Some(PointerSignal::AxisSource(99)), None] {
        let signals: Vec<_> = source
            .into_iter()
            .chain([axis(10, VERTICAL, 4.0), FRAME])
            .collect();
        assert_eq!(scrolls(&mut pointer, &signals), [step(0.0, -6.0)]);
    }
    let wheel_without_notches = [WHEEL, axis(10, VERTICAL, 10.0), FRAME];
    assert_eq!(
        scrolls(&mut pointer, &wheel_without_notches),
        [step(0.0, -15.0)]
    );
}

#[test]
fn a_non_finite_axis_value_is_refused() {
    let mut pointer = inside();
    let bad = [
        FINGER,
        axis(10, VERTICAL, f64::NAN),
        axis(10, HORIZONTAL, f64::INFINITY),
        axis(10, 2, 5.0),
        value120(7, 120),
        stop(10, u32::MAX),
        FRAME,
    ];
    assert_eq!(scrolls(&mut pointer, &bad), []);
    let beside_a_good_one = [axis(10, VERTICAL, f64::NAN), axis(10, VERTICAL, 4.0), FRAME];
    assert_eq!(
        scrolls(&mut pointer, &beside_a_good_one),
        [step(0.0, -6.0)],
        "the good one counts"
    );
    let huge = [FINGER, axis(10, VERTICAL, 1e300), FRAME];
    assert_eq!(scrolls(&mut pointer, &huge), [], "not finite in pixels");
    let most = [
        WHEEL,
        value120(VERTICAL, i32::MAX),
        value120(VERTICAL, 1),
        FRAME,
    ];
    let inputs = scrolls(&mut pointer, &most);
    assert!(inputs[0].dy_px.is_finite());
}

#[test]
fn an_ended_scroll_has_no_velocity() {
    let mut pointer = inside();
    let moves = [
        FINGER,
        axis(10, VERTICAL, 10.0),
        FRAME,
        axis(20, VERTICAL, 10.0),
        FINGER,
        FRAME,
    ];
    scrolls(&mut pointer, &moves);
    let still = ScrollInputPhase::End { velocity: [0.0; 2] };
    assert_eq!(
        steps(&mut pointer, &[PointerSignal::Leave]),
        [
            InputStep::Scroll(ScrollInput::new(PX.0, PX.1, 0.0, 0.0, NO_TIME, still)),
            InputStep::HoverEnd
        ]
    );
    let mut again = Vec::new();
    pointer.end(&mut |step| again.push(step));
    assert_eq!(again, [], "nothing is open outside the window");
}

/// A finger's moves down of `value` units, one every `every_ms` from `first_ms` on, and the stop
/// with the last of them, all read at `read_ns`, one event a little after the other.
fn finger_burst(
    pointer: &mut PointerState,
    (first_ms, every_ms, moves): (u32, u32, u32),
    value: f64,
    read_ns: i64,
) -> Vec<ScrollInput> {
    const HANDLING_NS: i64 = 20_000;
    let mut inputs = Vec::new();
    let mut now_ns = read_ns;
    let mut read = |signals: &[PointerSignal]| {
        for signal in signals {
            now_ns += HANDLING_NS;
            inputs.extend(scrolls_at(pointer, now_ns, &[*signal]));
        }
    };
    for i in 0..moves {
        let time_ms = first_ms + i * every_ms;
        read(&[FINGER, axis(time_ms, VERTICAL, value), FRAME]);
    }
    read(&[stop(first_ms + (moves - 1) * every_ms, VERTICAL), FRAME]);
    inputs
}

/// 2 px every 10 ms: a slow scroll of 200 px/s.
const SLOW: f64 = 2.0 / VIEWPORT.scale as f64;
const SLOW_PX_PER_S: f32 = 200.0;

fn assert_slow(inputs: &[ScrollInput]) {
    let [vx, vy] = end_velocity(inputs);
    assert!(vx == 0.0 && (vy + SLOW_PX_PER_S).abs() < 0.1, "{vx} {vy}");
}

#[test]
fn a_stall_keeps_a_scrolls_velocity() {
    let mut pointer = inside();
    scrolls(&mut pointer, &[FINGER, axis(1_000, VERTICAL, SLOW), FRAME]);
    let read_ns = NOW + 410 * NS_PER_MS;
    let inputs = finger_burst(&mut pointer, (1_010, 10, 40), SLOW, read_ns);
    assert_slow(&inputs);
}

#[test]
fn a_first_burst_keeps_its_velocity() {
    let inputs = finger_burst(&mut inside(), (1_000, 10, 40), SLOW, NOW);
    assert_slow(&inputs);
}

#[test]
fn a_scroll_of_an_instant_has_no_velocity() {
    let inputs = finger_burst(&mut inside(), (1_000, 1, 4), 20.0, NOW);
    assert_eq!(end_velocity(&inputs), [0.0; 2]);
}
