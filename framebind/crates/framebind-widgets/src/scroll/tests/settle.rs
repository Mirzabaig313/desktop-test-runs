use super::{
    DENSITY, Motion, Scroll, android_spline_position, fling_extent, frames_until_rest, scroll_at,
};

/// At rest `past_dp` dp before the start, and springing back.
fn bouncing(past_dp: f32, scale: f32) -> Scroll {
    let mut s = scroll_at(0.0, 2_000.0);
    s.set_scale(scale);
    s.offset = -past_dp;
    assert!(s.settle(0.0), "a bounce starts");
    s
}

/// A fling that ends at the top crosses it by about this much.
#[test]
fn a_bounce_under_half_a_pixel_ends() {
    let mut s = bouncing(0.37 / DENSITY, DENSITY);
    let offsets = frames_until_rest(&mut s, None);
    assert_eq!(offsets.len(), 1, "{offsets:?}");
    assert_eq!(offsets[0].to_bits(), 0.0_f32.to_bits(), "exactly the edge");
    assert_eq!(s.motion, Motion::Idle);
}

/// 0.3 dp is under half a pixel at density 1, and 0.79 px at density 2.625.
#[test]
fn the_bounce_rests_by_the_pixel_scale() {
    let mut one = bouncing(0.3, 1.0);
    assert_eq!(frames_until_rest(&mut one, None).len(), 1);
    let mut dense = bouncing(0.3, DENSITY);
    let offsets = frames_until_rest(&mut dense, None);
    assert_eq!(offsets.len(), 4, "{offsets:?}");
    let before_last = offsets[offsets.len() - 2];
    assert!(
        before_last.abs() * DENSITY >= 0.5,
        "it keeps springing while half a pixel out or more: {before_last}"
    );
    assert_eq!(offsets.last().copied(), Some(0.0), "exactly the edge");
}

#[test]
fn a_large_overscroll_springs_back_fully() {
    for (edge, side) in [(0.0, -1.0), (1_200.0, 1.0)] {
        let mut s = scroll_at(edge, 2_000.0);
        s.set_scale(DENSITY);
        s.offset = edge + side * 100.0;
        assert!(s.settle(0.0));
        let offsets = frames_until_rest(&mut s, None);
        assert_eq!(offsets.len(), 21, "side {side}");
        assert_eq!(offsets.last().copied(), Some(edge), "side {side}");
        let away: Vec<f32> = offsets.iter().map(|o| (o - edge).abs()).collect();
        assert!(
            away.windows(2).all(|w| w[1] <= w[0]),
            "a critically damped spring from rest never turns back: {away:?}"
        );
        assert_eq!(s.motion, Motion::Idle);
    }
}

/// The fling reaches the edge 0.01 ms before the frame ends. Judged by that rest of the frame, its
/// speed would count as none.
#[test]
fn a_late_edge_crossing_still_bounces() {
    let table = android_spline_position();
    let mut s = scroll_at(900.0, 1_800.0);
    s.set_scale(DENSITY);
    let (distance, duration) = fling_extent(4_000.0);
    assert!(s.fling(4_000.0));
    // The time at which the spline reaches the edge, 100 dp on.
    let share = 100.0 / distance;
    let k = (0..100)
        .find(|&k| table[k + 1] > share)
        .expect("inside the table");
    let width = table[k + 1] - table[k];
    let t_cross = (k as f32 + (share - table[k]) / width) / 100.0 * duration;
    assert!(s.step(t_cross + 0.01), "still moving");
    let Motion::Settling { v, .. } = s.motion else {
        panic!("bouncing: {:?}", s.motion);
    };
    assert!(v > 1_000.0, "it keeps its crossing speed: {v}");
}

#[test]
fn a_frame_of_no_time_changes_nothing() {
    let mut started = scroll_at(0.0, 2_000.0);
    started.set_scale(DENSITY);
    assert!(started.settle(-300.0));
    let before = (started.offset.to_bits(), started.motion);
    assert!(started.step(0.0), "still moving");
    assert_eq!((started.offset.to_bits(), started.motion), before);

    let mut out = bouncing(0.14, DENSITY);
    let before = (out.offset.to_bits(), out.motion);
    assert!(out.step(0.0), "still moving");
    assert_eq!((out.offset.to_bits(), out.motion), before);
}

#[test]
fn a_scale_that_is_not_usable_counts_as_one() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -1.0] {
        let mut s = bouncing(0.3, DENSITY);
        s.set_scale(bad);
        assert_eq!(frames_until_rest(&mut s, None).len(), 1, "scale {bad}");
    }
}

/// The first call after a release can come 1 ms later. The bounce moves 0.4 px in it but peaks
/// several pixels out.
#[test]
fn a_short_first_tick_still_bounces() {
    for first_ms in [1.0, 16.0] {
        let mut s = scroll_at(0.1, 2_000.0);
        s.set_scale(DENSITY);
        assert!(s.fling(-150.0));
        assert!(s.step(first_ms), "still moving after {first_ms} ms");
        let mut offsets = vec![s.offset];
        offsets.extend(frames_until_rest(&mut s, None));
        let furthest = offsets.iter().copied().fold(0.0_f32, f32::min);
        assert!(
            furthest * DENSITY < -2.0,
            "a first tick of {first_ms} ms: {furthest} dp out in {offsets:?}"
        );
        assert_eq!(offsets.last().copied(), Some(0.0), "exactly the edge");
    }
}

#[test]
fn a_release_past_the_edge_with_speed_survives_a_short_tick() {
    let mut s = scroll_at(0.0, 2_000.0);
    s.set_scale(DENSITY);
    s.offset = -0.1;
    assert!(s.settle(-150.0));
    assert!(s.step(1.0), "still moving after 1 ms");
    assert!(matches!(s.motion, Motion::Settling { .. }));
}

/// 22 dp/s is 0.48 px a frame at 120 Hz, but the spring peaks 0.8 px out.
#[test]
fn a_small_outward_bounce_at_120_hz_is_not_dropped() {
    let mut s = scroll_at(0.0, 2_000.0);
    s.set_scale(DENSITY);
    // A bounce first, so that the rest is judged by 8 ms frames.
    s.offset = -5.0;
    assert!(s.settle(0.0));
    while s.step(8.0) {}
    s.offset = 0.0;
    assert!(s.settle(-22.0));
    assert!(s.step(8.0), "not at rest while it moves out");
    let mut furthest = s.offset;
    while s.step(8.0) {
        furthest = furthest.min(s.offset);
    }
    assert!(furthest * DENSITY < -0.6, "it goes out: {furthest} dp");
    assert_eq!(s.offset, 0.0, "exactly the edge");
}

/// 0.1 dp out at 30 dp/s, with a first call after 1 ms.
#[test]
fn a_short_first_tick_towards_the_edge_is_not_a_snap() {
    let mut s = scroll_at(0.0, 2_000.0);
    s.set_scale(DENSITY);
    s.offset = -0.1;
    assert!(s.settle(30.0));
    assert!(s.step(1.0), "still moving after 1 ms");
    assert!(s.offset != 0.0, "not snapped: {}", s.offset);
}
