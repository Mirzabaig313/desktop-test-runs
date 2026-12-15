use super::*;

const MS: i64 = 1_000_000;

#[test]
fn uniform_stream_gives_its_speed() {
    let mut v = VelocityTracker::default();
    for i in 0..=10 {
        v.add(i * 10 * MS, 3.0 * i as f32, 100.0 - 2.0 * i as f32);
    }
    let (vx, vy) = v.velocity();
    assert!((vx - 300.0).abs() < 1e-3, "{vx}");
    assert!((vy + 200.0).abs() < 1e-3, "{vy}");
}

#[test]
fn too_few_samples_or_no_time_span_is_zero() {
    let mut v = VelocityTracker::default();
    assert_eq!(v.velocity(), (0.0, 0.0));
    v.add(5 * MS, 10.0, 10.0);
    assert_eq!(v.velocity(), (0.0, 0.0), "one sample");
    v.add(5 * MS, 50.0, 90.0);
    assert_eq!(v.velocity(), (0.0, 0.0), "two samples at one time");
    v.clear();
    v.add(0, 0.0, 0.0);
    v.add(10 * MS, 5.0, 0.0);
    assert!((v.velocity().0 - 500.0).abs() < 1e-3);
}

#[test]
fn only_the_last_100_ms_count() {
    let mut v = VelocityTracker::default();
    // Slow for 200 ms, then fast for 100 ms: only the fast part is in the window.
    for i in 0..20 {
        v.add(i * 10 * MS, i as f32, 0.0);
    }
    for i in 0..=10 {
        v.add((200 + i * 10) * MS, 20.0 + 10.0 * i as f32, 0.0);
    }
    assert!((v.velocity().0 - 1000.0).abs() < 1e-3, "{:?}", v.velocity());
}

#[test]
fn time_going_back_starts_again() {
    let mut v = VelocityTracker::default();
    v.add(100 * MS, 0.0, 0.0);
    v.add(110 * MS, 1000.0, 0.0);
    v.add(50 * MS, 0.0, 0.0);
    assert_eq!(v.velocity(), (0.0, 0.0), "only the sample after the jump");
    v.add(60 * MS, 0.0, 4.0);
    assert!((v.velocity().1 - 400.0).abs() < 1e-3);
}

#[test]
fn a_release_after_a_pause_has_no_velocity() {
    let mut v = VelocityTracker::default();
    v.add(0, 0.0, 0.0);
    v.add(10 * MS, 10.0, 0.0);
    assert!(
        (v.release_velocity(50 * MS).0 - 1000.0).abs() < 1e-3,
        "40 ms: moving"
    );
    assert_eq!(v.release_velocity(50 * MS + 1), (0.0, 0.0), "stopped");
    assert_eq!(v.release_velocity(i64::MAX), (0.0, 0.0));
    assert!(
        (v.release_velocity(i64::MIN).0 - 1000.0).abs() < 1e-3,
        "an earlier Up"
    );
}

#[test]
fn extreme_samples_stay_finite() {
    let mut v = VelocityTracker::default();
    v.add(0, -f32::MAX, f32::MAX);
    v.add(1, f32::MAX, -f32::MAX);
    let (vx, vy) = v.velocity();
    assert!(vx.is_finite() && vy.is_finite(), "{vx} {vy}");
    assert!(vx > 0.0 && vy < 0.0);
    let mut v = VelocityTracker::default();
    for i in 0..1000 {
        v.add(i64::MAX - 1000 + i, i as f32, 0.0);
    }
    assert!(v.samples.len() <= MAX_SAMPLES);
    assert!(v.velocity().0.is_finite());
}
