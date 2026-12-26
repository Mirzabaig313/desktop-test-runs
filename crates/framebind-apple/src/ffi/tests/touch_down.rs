//! Fingers that come to rest on a trackpad (`SCROLL_TOUCH_DOWN`): they stop what glides under the
//! pointer, start no scroll, and change nothing else.

use super::back::recorded;
use super::*;
use crate::codes::{SCROLL_CANCEL, SCROLL_TOUCH_DOWN};

const NOTHING: (f32, f32) = (0.0, 0.0);

/// Fingers come to rest over `at`.
fn rest(host: i64, at: (f32, f32), clock: &mut Clock) -> bool {
    scroll_over(host, at, SCROLL_TOUCH_DOWN, NOTHING, clock, NOTHING)
}

/// The List page gliding: a trackpad scroll let go at speed, three frames into its glide.
fn gliding_list() -> (i64, Clock) {
    let (host, mut clock) = list_host();
    trackpad_moves(host, -30.0, 6, &mut clock);
    scroll(host, SCROLL_END, NOTHING, (0.0, -3_000.0), &mut clock);
    for _ in 0..3 {
        framebind_host_frame(host, clock.next());
    }
    (host, clock)
}

/// The first row shown and where it is: what a scroll moves.
fn place(host: i64) -> (u32, f32) {
    let row = first_row(host);
    (row, row_y(host, row))
}

#[test]
fn resting_fingers_stop_a_glide() {
    let (host, mut clock) = gliding_list();
    let moving = place(host);
    framebind_host_frame(host, clock.next());
    assert_ne!(place(host), moving, "the list glides");
    rest(host, LIST_AT, &mut clock);
    framebind_host_frame(host, clock.next());
    let stopped = place(host);
    settle(host, &mut clock);
    assert_eq!(place(host), stopped, "and stays where the fingers met it");
    framebind_host_destroy(host);
}

#[test]
fn resting_fingers_start_no_scroll() {
    let (host, mut clock) = gliding_list();
    rest(host, LIST_AT, &mut clock);
    settle(host, &mut clock);
    let stopped = place(host);
    scroll(host, SCROLL_UPDATE, (0.0, -200.0), NOTHING, &mut clock);
    settle(host, &mut clock);
    assert_eq!(place(host), stopped, "an update needs a begin");
    // And the scroll that follows is a scroll as ever.
    trackpad_moves(host, -30.0, 6, &mut clock);
    framebind_host_frame(host, clock.next());
    assert_ne!(place(host), stopped);
    framebind_host_destroy(host);
}

#[test]
fn resting_fingers_at_rest_want_no_frame() {
    let (host, mut clock) = list_host();
    let before = (place(host), framebind_host_submitted_frames(host));
    assert!(!rest(host, LIST_AT, &mut clock), "nothing moved");
    assert!(!frame_due(host));
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "no timer");
    assert!(!framebind_host_frame(host, clock.next()));
    assert_eq!((place(host), framebind_host_submitted_frames(host)), before);
    framebind_host_destroy(host);
}

#[test]
fn resting_fingers_leave_a_press_alone() {
    let (host, mut clock) = list_host();
    drag_list_up(host, &mut clock);
    let held = place(host);
    rest(host, LIST_AT, &mut clock);
    // The button is still down: the list follows it on.
    let y = 900.0 - 100.0;
    mouse(host, TOUCH_MOVED, (390.0, y), &mut clock, false);
    framebind_host_frame(host, clock.next());
    assert_ne!(place(host), held, "the drag goes on");
    framebind_host_destroy(host);
}

#[test]
fn resting_fingers_leave_a_press_to_tap() {
    let (host, mut clock) = home_host();
    let at = middle_px(host, "List");
    mouse(host, TOUCH_BEGAN, at, &mut clock, true);
    rest(host, at, &mut clock);
    mouse(host, TOUCH_ENDED, at, &mut clock, false);
    settle(host, &mut clock);
    assert!(shows(host, "Back"), "the click opened the page");
    framebind_host_destroy(host);
}

#[test]
fn resting_fingers_stop_the_glide_after_a_press() {
    // A press that ended, or was taken away, is no press any more.
    for taken_away in [false, true] {
        let (host, mut clock) = list_host();
        mouse(host, TOUCH_BEGAN, LIST_AT, &mut clock, true);
        if taken_away {
            framebind_host_cancel_touches(host, clock.next());
        } else {
            mouse(host, TOUCH_ENDED, LIST_AT, &mut clock, false);
        }
        trackpad_moves(host, -30.0, 6, &mut clock);
        scroll(host, SCROLL_END, NOTHING, (0.0, -3_000.0), &mut clock);
        framebind_host_frame(host, clock.next());
        rest(host, LIST_AT, &mut clock);
        framebind_host_frame(host, clock.next());
        let stopped = place(host);
        settle(host, &mut clock);
        assert_eq!(place(host), stopped, "taken away: {taken_away}");
        framebind_host_destroy(host);
    }
}

#[test]
fn resting_fingers_leave_the_hover() {
    APP_MODE.set(AppMode::Hover);
    HOVER_LOG.with(|log| log.borrow_mut().clear());
    let (fake, _probe) = FakeBackend::new();
    let (host, mut clock) = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    framebind_host_hover(host, 100.0, 100.0, clock.next());
    rest(host, (100.0, 100.0), &mut clock);
    settle(host, &mut clock);
    assert_eq!(HOVER_LOG.with(|log| log.borrow().clone()), [true]);
    framebind_host_destroy(host);
}

#[test]
fn resting_fingers_stop_each_axis() {
    // The model scrolls sideways only; the list above scrolls down only.
    APP_MODE.set(AppMode::SwipePages);
    SCROLLER_OFFSET.set(50.0);
    let (fake, _probe) = FakeBackend::new();
    let (host, mut clock) = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    framebind_host_trackpad_back(host, true);
    recorded();
    SCROLLER_EVENTS.with(|events| events.borrow_mut().clear());
    rest(host, (390.0, 400.0), &mut clock);
    let events = SCROLLER_EVENTS.with(|events| events.borrow().clone());
    assert!(
        matches!(
            events[..],
            [
                AxisScroll::Begin { .. },
                AxisScroll::End { velocity_dp: 0.0 }
            ]
        ),
        "{events:?}"
    );
    assert_eq!(recorded(), [], "no Back swipe starts");
    framebind_host_destroy(host);
}

#[test]
fn resting_fingers_end_a_lost_swipe() {
    // New fingers on the trackpad say that the end of the swipe before them was lost.
    APP_MODE.set(AppMode::BackRecorder);
    let (fake, _probe) = FakeBackend::new();
    let (host, mut clock) = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    framebind_host_trackpad_back(host, true);
    scroll(host, SCROLL_BEGIN, (40.0, 0.0), NOTHING, &mut clock);
    assert_eq!(recorded().len(), 1, "the swipe started");
    assert!(rest(host, LIST_AT, &mut clock), "its cancel wants a frame");
    assert_eq!(recorded(), [BackEvent::Cancelled]);
    scroll(host, SCROLL_CANCEL, NOTHING, NOTHING, &mut clock);
    assert_eq!(recorded(), [], "nothing is left to cancel");
    framebind_host_destroy(host);
}

#[test]
fn a_touch_down_refuses_bad_values() {
    let (host, mut clock) = gliding_list();
    for slot in 0..6 {
        for bad in [f32::NAN, f32::INFINITY] {
            let refused = !scroll_with(host, SCROLL_TOUCH_DOWN, slot, bad, &mut clock);
            assert!(refused, "value {slot}");
        }
    }
    framebind_host_frame(host, clock.next());
    let moving = place(host);
    framebind_host_frame(host, clock.next());
    assert_ne!(place(host), moving, "the glide goes on");
    framebind_host_destroy(host);
    for handle in [0, host] {
        assert!(!framebind_host_scroll(
            handle,
            SCROLL_TOUCH_DOWN,
            1.0,
            1.0,
            0.0,
            0.0,
            0.0,
            0.0,
            1_000
        ));
    }
}

#[test]
fn a_touch_down_at_rest_allocates_nothing() {
    let (host, mut clock) = list_host();
    for _ in 0..4 {
        rest(host, LIST_AT, &mut clock);
        framebind_host_frame(host, clock.next());
    }
    let (time, (x, y)) = (clock.next(), LIST_AT);
    let ops = heap::ops_here(|| {
        framebind_host_scroll(host, SCROLL_TOUCH_DOWN, x, y, 0.0, 0.0, 0.0, 0.0, time);
    });
    assert_eq!(ops, 0);
    framebind_host_destroy(host);
}
