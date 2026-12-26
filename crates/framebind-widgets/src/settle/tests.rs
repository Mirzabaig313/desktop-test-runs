//! The half-pixel settle rule on plain numbers: distance, speed and the length of a frame.

use framebind_core::SpringConfig;

use super::{RestFrame, SETTLE_PX, is_settled_px, spring_toward, valid_scale};

/// A 120 Hz frame, in ms.
const FRAME_MS: f32 = 8.0;

#[test]
fn under_half_a_pixel_and_slow_is_settled() {
    assert!(is_settled_px(0.3, 10.0, FRAME_MS));
}

#[test]
fn near_but_fast_is_not_settled() {
    // 200 px/s over 8 ms moves 1.6 px in a frame.
    assert!(!is_settled_px(0.3, 200.0, FRAME_MS));
}

#[test]
fn slow_but_a_pixel_away_is_not_settled() {
    assert!(!is_settled_px(1.0, 0.0, FRAME_MS));
}

#[test]
fn exactly_half_a_pixel_away_is_not_settled() {
    assert_eq!(SETTLE_PX, 0.5);
    assert!(!is_settled_px(SETTLE_PX, 0.0, FRAME_MS));
    assert!(is_settled_px(0.49, 0.0, FRAME_MS));
}

#[test]
fn half_a_pixel_per_frame_is_not_settled() {
    // 500 px/s over 1 ms is exactly 0.5 px.
    assert!(!is_settled_px(0.0, 500.0, 1.0));
    assert!(is_settled_px(0.0, 499.0, 1.0));
}

#[test]
fn a_zero_frame_judges_by_distance_alone() {
    assert!(is_settled_px(0.3, 1_000_000.0, 0.0));
    assert!(!is_settled_px(0.7, 0.0, 0.0));
}

#[test]
fn direction_does_not_matter() {
    assert!(is_settled_px(-0.3, -10.0, FRAME_MS));
    assert!(!is_settled_px(-0.7, 0.0, FRAME_MS));
    assert!(!is_settled_px(0.0, -200.0, FRAME_MS));
}

#[test]
fn a_scale_that_is_not_usable_is_one() {
    assert_eq!(valid_scale(2.625), 2.625);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -2.0] {
        assert_eq!(valid_scale(bad), 1.0, "{bad}");
    }
}

#[test]
fn a_short_first_call_is_judged_by_a_whole_frame() {
    let mut frame = RestFrame::new();
    // The first call after a start: 1 ms since the start, judged by a 60 Hz frame.
    assert!((frame.judge_by(1.0) - 1_000.0 / 60.0).abs() < 1e-4);
    // Then the display's own 8 ms frames, each judged by itself.
    assert_eq!(frame.judge_by(8.0), 8.0);
    assert_eq!(frame.judge_by(8.0), 8.0);
    // A stalled frame is judged by itself, and holds the next one to it.
    assert_eq!(frame.judge_by(40.0), 40.0);
    assert_eq!(frame.judge_by(8.0), 40.0);
    assert_eq!(frame.judge_by(8.0), 8.0);
}

#[test]
fn a_frame_that_is_not_a_time_counts_as_none() {
    let mut frame = RestFrame::new();
    assert_eq!(frame.judge_by(8.0), 1_000.0 / 60.0);
    assert_eq!(frame.judge_by(f32::NAN), 8.0);
    assert_eq!(frame.judge_by(-3.0), 0.0);
    assert_eq!(frame.judge_by(8.0), 8.0);
}

/// One step of SNAPPY from `x` at `v` towards 0, drawn at 2.625 px per dp: whether it moves,
/// and where it is after.
fn step(x: f32, v: f32, frame_ms: f32) -> (bool, f32, f32) {
    let (mut x, mut v) = (x, v);
    let moving = spring_toward(
        SpringConfig::SNAPPY,
        &mut x,
        &mut v,
        0.0,
        (frame_ms, frame_ms),
        2.625,
    );
    (moving, x, v)
}

#[test]
fn a_spring_at_rest_snaps_exactly_to_its_target() {
    let (moving, x, v) = step(0.14, 0.0, 16.0);
    assert!(!moving);
    assert_eq!(
        (x.to_bits(), v.to_bits()),
        (0.0_f32.to_bits(), 0.0_f32.to_bits())
    );
}

#[test]
fn a_spring_far_out_goes_on() {
    let (moving, x, _) = step(100.0, 0.0, 16.0);
    assert!(moving && x < 100.0 && x > 0.0);
}

#[test]
fn a_spring_at_its_target_with_no_speed_does_not_move() {
    let (moving, x, v) = step(0.0, 0.0, 16.0);
    assert!(!moving && x == 0.0 && v == 0.0);
}

/// A spring still moving away from its target is not at rest, though a frame moves it by under
/// half a pixel: 22 dp/s at 120 Hz is 0.48 px a frame, and it peaks 0.8 px out. Moving towards
/// its target at the same speed it is at rest.
#[test]
fn a_spring_moving_away_is_not_at_rest_until_its_peak_is() {
    let (moving, ..) = step(0.0, 22.0, 8.0);
    assert!(moving, "peaks 0.8 px out");
    let (moving, ..) = step(0.0, -22.0, 8.0);
    assert!(moving, "the same speed outward on the other side");
    let (moving, ..) = step(0.0, 10.0, 8.0);
    assert!(!moving, "peaks 0.37 px out: under half a pixel");
    // Towards the target: nothing is left to go out.
    let (moving, ..) = step(0.15, -10.0, 8.0);
    assert!(!moving);
}

/// A step takes the time given and the rest is judged by the frame: a spring moving towards its
/// target at 150 dp/s looks slow over a 0.1 ms step and would snap; over the 16 ms frame it does
/// not.
#[test]
fn rest_is_judged_by_the_frame_not_the_step() {
    let (mut x, mut v) = (0.1_f32, -150.0_f32);
    let by_step = spring_toward(SpringConfig::SNAPPY, &mut x, &mut v, 0.0, (0.1, 0.1), 2.625);
    assert!(!by_step, "judged by its 0.1 ms step");
    let (mut x, mut v) = (0.1_f32, -150.0_f32);
    let by_frame = spring_toward(
        SpringConfig::SNAPPY,
        &mut x,
        &mut v,
        0.0,
        (0.1, 16.0),
        2.625,
    );
    assert!(by_frame, "judged by the frame");
}
