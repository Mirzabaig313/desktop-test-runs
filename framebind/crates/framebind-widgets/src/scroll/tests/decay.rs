//! The decay: UIKit's deceleration, the speed times 0.998 every millisecond, on the physics
//! alone and as a scroll view's fling.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{BuildCx, FlingConfig, FlingCurve, Signal};
use framebind_test::TestApp;

use super::super::decay::{decay_duration_ms, decay_offset, decay_time_at};
use super::super::physics::DECAY_STOP_SPEED;
use super::{FRAME_MS, Motion, Scroll, frames_until_rest, scroll_at};

const RATE_PER_MS: f64 = 0.998;

/// The distance a decay from `v0` dp/s travels left to run out, in dp: `v0 / 1000 / -ln(0.998)`.
fn formula_distance(v0: f32) -> f32 {
    (f64::from(v0) / 1_000.0 / -RATE_PER_MS.ln()) as f32
}

fn decay_config() -> FlingConfig {
    FlingConfig::new(FlingCurve::Decay, 20.0, 8_000.0)
}

/// A scroll over `content` dp, at `offset`, released by a finger moving up at `v` dp/s on the
/// decay: the content goes on towards the end.
fn released_on_decay(offset: f32, content: f32, v: f32) -> Scroll {
    let mut s = scroll_at(offset, content);
    s.drag_start(0.0);
    assert!(
        s.release_with(-v, decay_config(), &mut |_| false),
        "a release at {v} dp/s flings"
    );
    s
}

#[test]
fn decay_distance_matches_the_formula() {
    for v0 in [500.0, 2_000.0, 8_000.0] {
        let want = formula_distance(v0);
        let end = decay_offset(v0, decay_duration_ms(v0, DECAY_STOP_SPEED));
        assert!((end - want).abs() <= 0.5, "{v0}: {end} against {want}");
        let mut s = released_on_decay(0.0, 6_000.0, v0);
        frames_until_rest(&mut s, None);
        assert!(
            (s.offset - want).abs() <= 0.5,
            "{v0}: the view ends at {} against {want}",
            s.offset
        );
        assert_eq!(s.motion, Motion::Idle);
    }
}

#[test]
fn decay_duration_matches_the_formula() {
    for (v0, stop) in [(500.0_f32, 0.5_f32), (2_000.0, 0.5), (8_000.0, 5.0)] {
        let want = (f64::from(stop) / f64::from(v0)).ln() / RATE_PER_MS.ln();
        let got = f64::from(decay_duration_ms(v0, stop));
        assert!(
            (got - want).abs() <= f64::from(FRAME_MS),
            "{v0} to {stop}: {got} ms against {want}"
        );
    }
    // The view runs for that long: its frames are the duration over the frame, to one frame.
    let mut s = released_on_decay(0.0, 6_000.0, 2_000.0);
    let frames = frames_until_rest(&mut s, None).len() as f32;
    let want = decay_duration_ms(2_000.0, DECAY_STOP_SPEED) / FRAME_MS;
    assert!(
        (frames - want).abs() <= 1.0,
        "{frames} frames against {want}"
    );
}

#[test]
fn a_slow_release_has_no_duration() {
    assert_eq!(decay_duration_ms(0.4, DECAY_STOP_SPEED), 0.0);
    assert_eq!(decay_duration_ms(0.0, DECAY_STOP_SPEED), 0.0);
    assert_eq!(decay_offset(1_000.0, 0.0), 0.0);
}

#[test]
fn decay_takes_no_notice_of_the_frame_length() {
    let mut ends = Vec::new();
    for frame_ms in [1.0, 8.0, 16.0, 33.0] {
        let mut s = released_on_decay(0.0, 6_000.0, 3_000.0);
        let mut frames = 0;
        while s.advance(frame_ms, None, &mut |_| false) {
            frames += 1;
            assert!(frames < 20_000, "{frame_ms} ms frames never end");
        }
        ends.push(s.offset);
    }
    let first = ends[0];
    assert!(
        ends.iter().all(|e| (e - first).abs() <= 0.5),
        "the same end for every frame length: {ends:?}"
    );
}

#[test]
fn the_decay_slows_by_its_rate() {
    // A decay from 1,000 dp/s: after 1,000 ms the speed is 1,000 times 0.998 to the 1,000th, and
    // the distance is what that speed gave up.
    let v0 = 1_000.0_f32;
    let left = (f64::from(v0) * RATE_PER_MS.powi(1_000)) as f32;
    let at = decay_offset(v0, 1_000.0);
    let want = (v0 - left) / 1_000.0 / -(RATE_PER_MS.ln() as f32);
    assert!((at - want).abs() < 0.05, "{at} against {want}");
}

#[test]
fn a_decay_hands_its_speed_to_the_bounce() {
    // 100 dp from the end at 3,000 dp/s: the speed there is the release speed less
    // `-1000 ln(0.998)` per dp travelled, and the bounce takes it on.
    assert_eq!(decay_time_at(3_000.0, 0.0), (0.0, 3_000.0));
    let crossing = 3_000.0 - 100.0 * 1_000.0 * -(RATE_PER_MS.ln() as f32);
    let (time, speed) = decay_time_at(3_000.0, 100.0);
    assert!((speed - crossing).abs() < 0.5, "{speed} against {crossing}");
    assert!(time > 30.0 && time < 40.0, "{time} ms");
    let mut s = released_on_decay(900.0, 1_800.0, 3_000.0);
    // Frames of 1 ms, so the bounce has run under a millisecond of its spring when it shows.
    while matches!(s.motion, Motion::Flinging(_)) {
        assert!(s.step(1.0), "still moving");
    }
    let Motion::Settling { v, side, .. } = s.motion else {
        panic!("a bounce at the edge: {:?}", s.motion);
    };
    assert_eq!(side, 1.0, "past the end");
    assert!(
        (v - crossing).abs() < crossing * 0.05,
        "{v} against {crossing}"
    );
}

/// `Env::fling` of an app whose host never set it.
fn fling_of_a_fresh_app() -> FlingConfig {
    let slot: Rc<Cell<Option<Signal<FlingConfig>>>> = Rc::default();
    let keep = slot.clone();
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            keep.set(Some(cx.env().fling));
            cx.element()
        }
    });
    let fling = slot.get().expect("built");
    app.update(|| fling.get_untracked())
}

#[test]
fn android_default_is_still_the_spline() {
    let config = fling_of_a_fresh_app();
    assert_eq!(config.curve, FlingCurve::Spline);
    assert_eq!(config, FlingConfig::default());
}
