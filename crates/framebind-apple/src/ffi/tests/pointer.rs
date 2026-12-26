//! A pointer that is not pressed, through the exports: hover reaches the app, the cursor it asks
//! for comes back as a code, and a bad position or handle changes nothing.

use super::*;
use crate::codes::{CURSOR_DEFAULT, CURSOR_TEXT};

/// Over the hover box of `AppMode::Hover`, and beside it, in px at `SCALE`.
const INSIDE: (f32, f32) = (100.0, 100.0);
const OUTSIDE: (f32, f32) = (500.0, 500.0);

/// A host whose root holds a box at the top left that records its hover and asks for the text
/// cursor, drawing into a fake backend.
fn hover_host() -> (i64, Clock) {
    APP_MODE.set(AppMode::Hover);
    HOVER_LOG.with(|log| log.borrow_mut().clear());
    let (fake, _probe) = FakeBackend::new();
    let made = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    made
}

fn hovered(host: i64, (x, y): (f32, f32), clock: &mut Clock) -> bool {
    framebind_host_hover(host, x, y, clock.next())
}

/// The host's last pointer time, in ns: the one a touch, a scroll and a hover share.
fn last_touch(host: i64) -> i64 {
    host_of(host)
        .expect("a live host")
        .core_mut()
        .last_touch_ns()
}

/// What the box's hover handler has seen so far.
fn seen() -> Vec<bool> {
    HOVER_LOG.with(|log| log.borrow().clone())
}

#[test]
fn hover_reaches_the_app() {
    let (host, mut clock) = hover_host();
    assert!(hovered(host, INSIDE, &mut clock), "entering repaints");
    assert_eq!(seen(), [true]);
    hovered(host, (INSIDE.0 + 4.0, INSIDE.1), &mut clock);
    assert_eq!(seen(), [true], "a move inside is no new entry");
    assert!(hovered(host, OUTSIDE, &mut clock));
    assert_eq!(seen(), [true, false]);
    hovered(host, INSIDE, &mut clock);
    assert!(
        framebind_host_hover_end(host),
        "the pointer left the window"
    );
    assert_eq!(seen(), [true, false, true, false]);
    settle(host, &mut clock);
    assert!(!framebind_host_hover_end(host), "nothing is hovered now");
    assert_eq!(
        framebind_host_next_deadline_ns(host),
        -1,
        "a settled hover leaves no timer"
    );
    framebind_host_destroy(host);
}

#[test]
fn cursor_reports_the_hovered_cursor() {
    let (host, mut clock) = hover_host();
    assert_eq!(
        framebind_host_cursor(host),
        CURSOR_DEFAULT,
        "before a hover"
    );
    hovered(host, INSIDE, &mut clock);
    assert_eq!(framebind_host_cursor(host), CURSOR_TEXT, "over the box");
    hovered(host, OUTSIDE, &mut clock);
    assert_eq!(framebind_host_cursor(host), CURSOR_DEFAULT, "beside it");
    hovered(host, INSIDE, &mut clock);
    framebind_host_hover_end(host);
    assert_eq!(
        framebind_host_cursor(host),
        CURSOR_DEFAULT,
        "the pointer left"
    );
    framebind_host_destroy(host);
}

#[test]
fn hover_refuses_non_finite_positions() {
    let (host, mut clock) = hover_host();
    hovered(host, INSIDE, &mut clock);
    let before = last_touch(host);
    for (x, y) in [
        (f32::NAN, 1.0),
        (1.0, f32::NAN),
        (f32::INFINITY, 1.0),
        (1.0, f32::NEG_INFINITY),
    ] {
        assert!(!framebind_host_hover(host, x, y, clock.next()), "{x} {y}");
    }
    assert_eq!(last_touch(host), before, "a refused hover leaves the time");
    assert_eq!(seen(), [true], "and the hover");
    framebind_host_destroy(host);
}

#[test]
fn hover_times_go_through_touch_time() {
    let (host, _clock) = hover_host();
    let base = 100_000_000_000;
    let mut earlier = 0;
    for (sent, expected) in [
        (base, base),
        (base - 1_000_000_000, base),
        (base - 20_000_000_000, base - 20_000_000_000),
        (0, base - 20_000_000_000),
        (-5, base - 20_000_000_000),
    ] {
        framebind_host_hover(host, INSIDE.0, INSIDE.1, sent);
        assert_eq!(last_touch(host), expected, "sent {sent}");
        assert_eq!(expected, touch_time(earlier, sent), "as touch_time says");
        earlier = last_touch(host);
    }
    framebind_host_destroy(host);
}

#[test]
fn hover_on_a_destroyed_handle_is_refused() {
    let host = new_host();
    framebind_host_destroy(host);
    for handle in [0, host] {
        assert!(!framebind_host_hover(handle, 1.0, 1.0, 1_000));
        assert!(!framebind_host_hover_end(handle));
        assert_eq!(framebind_host_cursor(handle), CURSOR_DEFAULT);
    }
}

#[test]
fn a_hover_inside_one_element_allocates_nothing() {
    let (host, mut clock) = hover_host();
    // The first hovers enter the box and size the core's path buffers.
    for step in 0..4 {
        hovered(host, (INSIDE.0 + step as f32, INSIDE.1), &mut clock);
        framebind_host_frame(host, clock.next());
    }
    let time = clock.next();
    assert_eq!(
        heap::ops_here(|| {
            framebind_host_hover(host, INSIDE.0 + 8.0, INSIDE.1, time);
        }),
        0,
        "a move inside the same element"
    );
    assert_eq!(
        heap::ops_here(|| {
            framebind_host_cursor(host);
        }),
        0,
        "the shell asks after every hover and frame"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_hover_over_no_target_allocates_nothing() {
    let (host, mut clock) = hover_host();
    for step in 0..4 {
        hovered(host, (OUTSIDE.0 + step as f32, OUTSIDE.1), &mut clock);
        framebind_host_frame(host, clock.next());
    }
    let time = clock.next();
    assert_eq!(
        heap::ops_here(|| {
            framebind_host_hover(host, OUTSIDE.0 + 8.0, OUTSIDE.1, time);
        }),
        0,
        "a move over the bare window"
    );
    framebind_host_destroy(host);
}
