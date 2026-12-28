use framebind_core::SpringConfig;

use super::{RestFrame, SETTLE_PX, is_settled_px, spring_toward, valid_scale};

/// 120 Hz.
const FRAME_MS: f32 = 8.0;

#[test]
fn under_half_a_pixel_and_slow_is_settled() {
    assert!(is_settled_px(0.3, 10.0, FRAME_MS));
}

#[test]
fn near_but_fast_is_not_settled() {
    // 200 px/s is 1.6 px in 8 ms.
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
    // 500 px/s is exactly 0.5 px in 1 ms.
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
    // 1 ms after the start, judged by a 60 Hz frame.
    assert!((frame.judge_by(1.0) - 1_000.0 / 60.0).abs() < 1e-4);
    assert_eq!(frame.judge_by(8.0), 8.0);
    assert_eq!(frame.judge_by(8.0), 8.0);
    // A long frame is judged by itself, and the next one by it.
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

/// One step from `x` at `v` towards 0, at 2.625 px per dp. Returns whether it still moves, and the
/// new `x` and `v`.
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

/// 22 dp/s at 120 Hz is only 0.48 px a frame, but the spring peaks 0.8 px out.
#[test]
fn a_spring_moving_away_is_not_at_rest_until_its_peak_is() {
    let (moving, ..) = step(0.0, 22.0, 8.0);
    assert!(moving, "peaks 0.8 px out");
    let (moving, ..) = step(0.0, -22.0, 8.0);
    assert!(moving, "the same speed outward on the other side");
    let (moving, ..) = step(0.0, 10.0, 8.0);
    assert!(!moving, "peaks 0.37 px out: under half a pixel");
    let (moving, ..) = step(0.15, -10.0, 8.0);
    assert!(!moving);
}

/// At 150 dp/s the spring looks slow over a 0.1 ms step, but not over the 16 ms frame.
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
