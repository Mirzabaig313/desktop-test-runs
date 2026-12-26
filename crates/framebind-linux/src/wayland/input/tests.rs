//! The event clock, the window's geometry and one frame's list.

use super::*;

const NOW: i64 = 5_000_000_000;

fn moment(scale: f32) -> Moment {
    Moment {
        viewport: Viewport {
            width_px: 800,
            height_px: 600,
            scale,
        },
        now_ns: NOW,
        others_pressed: false,
    }
}

#[test]
fn events_read_together_keep_their_distance() {
    let mut clock = EventClock::default();
    assert_eq!(clock.time_ns(1_000, NOW), NOW, "the first is its receipt");
    // The UI thread was busy: the next three are read at once, 24 ms later.
    let read = NOW + 24 * NS_PER_MS;
    let times = [1_008, 1_016, 1_024].map(|ms| clock.time_ns(ms, read));
    assert_eq!(times, [8, 16, 24].map(|ms| NOW + ms * NS_PER_MS));
}

#[test]
fn a_late_read_keeps_the_distances() {
    let mut clock = EventClock::default();
    clock.time_ns(1_000, NOW);
    let read = NOW + 9_000 * NS_PER_MS;
    let times = [1_010, 1_020, 2_000].map(|ms| clock.time_ns(ms, read));
    assert_eq!(times, [10, 20, 1_000].map(|ms| NOW + ms * NS_PER_MS));
}

#[test]
fn no_event_lies_in_the_future() {
    let mut clock = EventClock::default();
    // The first event waited 10 ms to be read, the second did not.
    clock.time_ns(1_000, NOW);
    let read = NOW + 8 * NS_PER_MS;
    assert_eq!(clock.time_ns(1_018, read), read);
    assert_eq!(
        clock.time_ns(1_019, read + NS_PER_MS),
        read + NS_PER_MS,
        "the later ones count from it"
    );
}

#[test]
fn a_jump_of_the_clock_starts_over() {
    let mut clock = EventClock::default();
    clock.time_ns(1_000_000, NOW);
    let read = NOW + 20 * NS_PER_MS;
    assert_eq!(clock.time_ns(5, read), read, "a step back of minutes");
    assert_eq!(
        clock.time_ns(u32::MAX, read + 1),
        read - 6 * NS_PER_MS,
        "the later ones count from it"
    );
    let late = read + MAX_EVENT_LAG_NS + NS_PER_MS;
    assert_eq!(clock.time_ns(5, late), late, "too far behind");
}

#[test]
fn a_stamp_of_the_frame_clock_is_its_time() {
    // The clock's ms have wrapped: 2^32 ms and 1,500 more.
    let now_ms = (1_i64 << 32) + 1_500;
    let now_ns = now_ms * NS_PER_MS + 7;
    for (stamp_ms, lag_ms) in [
        (1_500, 0),
        (1_100, 400),
        (u32::MAX, 1_501),
        (1_500_u32.wrapping_sub(MAX_FIRST_LAG_MS), 2_000),
    ] {
        assert_eq!(
            EventClock::default().time_ns(stamp_ms, now_ns),
            (now_ms - lag_ms) * NS_PER_MS,
            "{stamp_ms}"
        );
    }
    for stamp_ms in [1_501, 1_499_u32.wrapping_sub(MAX_FIRST_LAG_MS)] {
        let time_ns = EventClock::default().time_ns(stamp_ms, now_ns);
        assert_eq!(time_ns, now_ns, "{stamp_ms} is on another clock");
    }
    assert_eq!(
        EventClock::default().time_ns(0, NS_PER_MS / 2),
        NS_PER_MS / 2,
        "0 is no time for the host"
    );
}

#[test]
fn a_burst_of_unknown_distance_has_one_time() {
    let mut clock = EventClock::default();
    let times = [0, 8, 16].map(|i| clock.time_ns(1_000 + i, NOW + i64::from(i) * 10_000));
    assert_eq!(times, [NOW; 3]);
    let next = NOW + MIN_UNKNOWN_STEP_NS;
    assert_eq!(clock.time_ns(1_500, next), next, "read later");
}

#[test]
fn the_event_time_wraps() {
    let mut clock = EventClock::default();
    clock.time_ns(u32::MAX - 3, NOW);
    let read = NOW + 8 * NS_PER_MS;
    assert_eq!(clock.time_ns(4, read), read, "8 ms after, over the wrap");
}

#[test]
fn a_position_is_scaled_and_checked() {
    assert_eq!(moment(1.5).position(10.0, 20.5), Some((15.0, 30.75)));
    for (x, y) in [
        (f64::NAN, 1.0),
        (1.0, f64::INFINITY),
        (f64::NEG_INFINITY, 1.0),
        (1e300, 1.0),
    ] {
        assert_eq!(moment(1.5).position(x, y), None, "{x} {y}");
    }
}

#[test]
fn the_far_edges_are_outside() {
    let moment = moment(1.0);
    assert!(moment.is_inside((0.0, 0.0)));
    assert!(moment.is_inside((799.9, 599.9)));
    for outside in [(800.0, 10.0), (10.0, 600.0), (-0.1, 10.0), (10.0, -0.1)] {
        assert!(!moment.is_inside(outside), "{outside:?}");
    }
}

#[test]
fn a_full_batch_refuses_and_keeps_its_order() {
    let mut batch = Batch::<u32, 2>::default();
    assert!(batch.push(7));
    assert!(batch.push(8));
    assert!(!batch.push(9));
    assert!(batch.iter().eq([7, 8]));
}
