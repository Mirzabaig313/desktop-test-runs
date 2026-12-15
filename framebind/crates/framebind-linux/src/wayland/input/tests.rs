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
fn no_event_lies_in_the_future() {
    let mut clock = EventClock::default();
    // The first event waited 10 ms to be read, the second did not.
    clock.time_ns(1_000, NOW);
    let read = NOW + 2 * NS_PER_MS;
    assert_eq!(clock.time_ns(1_012, read), read);
    assert_eq!(
        clock.time_ns(1_013, read + NS_PER_MS),
        read + NS_PER_MS,
        "the later ones count from it"
    );
}

#[test]
fn a_jump_of_the_clock_starts_over() {
    let mut clock = EventClock::default();
    clock.time_ns(1_000_000, NOW);
    let read = NOW + NS_PER_MS;
    assert_eq!(clock.time_ns(5, read), read, "a step back of minutes");
    assert_eq!(
        clock.time_ns(u32::MAX, read + 1),
        read - 6 * NS_PER_MS,
        "the later ones count from it"
    );
    let late = read + 10 * MAX_EVENT_LAG_NS;
    assert_eq!(clock.time_ns(6, late), late, "too far behind");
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
