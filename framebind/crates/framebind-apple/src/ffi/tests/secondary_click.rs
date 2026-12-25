//! The secondary click through its export: it runs the handler under the point once and presses
//! nothing, on a root with one box (`AppMode::Clicks`), and opens a text field's menu on the
//! gallery.

use framebind_core::PointerButton;
use framebind_host::host::{ACTION_DOWN, ACTION_UP};

use super::back::recorded;
use super::input::info;
use super::*;
use crate::codes::{SWIPE_BEGIN, SWIPE_CANCEL};

/// In the box, and beside it, in px at `SCALE`.
const INSIDE: (f32, f32) = (100.0, 60.0);
const OUTSIDE: (f32, f32) = (500.0, 500.0);

fn clicks_host() -> (i64, Clock) {
    APP_MODE.set(AppMode::Clicks);
    let (fake, _probe) = FakeBackend::new();
    let made = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    seen();
    recorded();
    made
}

/// The box's clicks since the last call.
fn seen() -> Vec<BoxClick> {
    CLICKS.with(|clicks| std::mem::take(&mut *clicks.borrow_mut()))
}

fn secondary(host: i64, (x, y): (f32, f32), clock: &mut Clock) -> bool {
    framebind_host_secondary_click(host, x, y, clock.next())
}

#[test]
fn a_secondary_click_runs_its_handler_once() {
    let (host, mut clock) = clicks_host();
    secondary(host, INSIDE, &mut clock);
    assert_eq!(seen(), [BoxClick::Secondary(50.0, 30.0)], "in the box's dp");
    secondary(host, OUTSIDE, &mut clock);
    settle(host, &mut clock);
    assert_eq!(seen(), [], "beside the box nothing runs");
    framebind_host_destroy(host);
}

#[test]
fn a_secondary_click_leaves_the_next_click_whole() {
    let (host, mut clock) = clicks_host();
    secondary(host, INSIDE, &mut clock);
    seen();
    click_at(host, &mut clock, INSIDE);
    assert_eq!(seen(), [BoxClick::Tap], "no press was left behind");
    framebind_host_destroy(host);
}

#[test]
fn a_primary_press_keeps_the_pointer() {
    let (host, mut clock) = clicks_host();
    mouse(host, TOUCH_BEGAN, INSIDE, &mut clock, true);
    secondary(host, INSIDE, &mut clock);
    assert_eq!(seen(), [], "nothing while the button is down");
    mouse(host, TOUCH_ENDED, INSIDE, &mut clock, false);
    assert_eq!(seen(), [BoxClick::Tap], "and the press still taps");
    framebind_host_destroy(host);
}

#[test]
fn a_secondary_click_refuses_bad_positions() {
    let (host, mut clock) = clicks_host();
    secondary(host, OUTSIDE, &mut clock);
    let time = || {
        host_of(host)
            .expect("a live host")
            .core_mut()
            .last_touch_ns()
    };
    let before = time();
    for at in [
        (f32::NAN, 60.0),
        (100.0, f32::NAN),
        (f32::INFINITY, 60.0),
        (100.0, f32::NEG_INFINITY),
    ] {
        assert!(!secondary(host, at, &mut clock), "{at:?}");
    }
    assert_eq!(seen(), []);
    assert_eq!(time(), before, "not even the last pointer time moved");
    framebind_host_destroy(host);
}

#[test]
fn a_secondary_click_refuses_dead_handles() {
    let host = new_host();
    framebind_host_destroy(host);
    for handle in [0, host] {
        assert!(!framebind_host_secondary_click(handle, 1.0, 1.0, 1_000));
    }
}

#[test]
fn a_secondary_click_takes_a_time_that_goes_back() {
    let (host, mut clock) = clicks_host();
    let last = clock.next();
    framebind_host_hover(host, OUTSIDE.0, OUTSIDE.1, last);
    for bad in [0, -5, last - 1_000] {
        framebind_host_secondary_click(host, INSIDE.0, INSIDE.1, bad);
        let kept = host_of(host)
            .expect("a live host")
            .core_mut()
            .last_touch_ns();
        assert_eq!(kept, last, "sent {bad}");
    }
    assert_eq!(seen().len(), 3, "each still clicks");
    framebind_host_destroy(host);
}

#[test]
fn a_back_swipe_takes_no_secondary_click() {
    // The page under the pointer slides away: the click is dropped and the swipe goes on.
    let (host, mut clock) = clicks_host();
    assert!(framebind_host_back_swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    recorded();
    assert!(!secondary(host, INSIDE, &mut clock));
    assert_eq!(seen(), []);
    assert_eq!(recorded(), [], "the swipe is not disturbed");
    framebind_host_back_swipe(host, SWIPE_CANCEL, 0.0, 0.0);
    secondary(host, INSIDE, &mut clock);
    assert_eq!(seen().len(), 1, "after it the click runs");
    framebind_host_destroy(host);
}

#[test]
fn a_secondary_click_opens_the_fields_menu() {
    let (host, mut clock) = fields_host();
    let name = middle_px(host, "Name");
    assert!(secondary(host, name, &mut clock), "it wants a frame");
    settle(host, &mut clock);
    assert_eq!(focused_label(host).as_deref(), Some("Name"));
    assert!(info(host).is_some(), "the field has the keyboard");
    assert!(shows(host, "Paste"), "its menu is open");
    framebind_host_destroy(host);
}

#[test]
fn a_secondary_click_adds_no_heap_over_the_core() {
    let (host, mut clock) = clicks_host();
    // Warm up: the click list, the hit path and the app's own lists have their room.
    for _ in 0..4 {
        secondary(host, OUTSIDE, &mut clock);
        framebind_host_frame(host, clock.next());
    }
    let time = clock.next();
    let through_export = heap::ops_here(|| {
        framebind_host_secondary_click(host, OUTSIDE.0, OUTSIDE.1, time);
    });
    framebind_host_frame(host, clock.next());
    let time = clock.next();
    let mut held = host_of(host).expect("a live host");
    let through_core = heap::ops_here(|| {
        for action in [ACTION_DOWN, ACTION_UP] {
            let sample = PointerSample::new(action, 0, TOOL_TYPE_MOUSE, OUTSIDE.0, OUTSIDE.1, time);
            held.core_mut()
                .mouse_button(sample, PointerButton::Secondary, &mut NoAccent);
        }
    });
    drop(held);
    assert_eq!(through_export, through_core, "the export adds nothing");
    framebind_host_destroy(host);
}

#[test]
fn a_secondary_click_leaves_no_frame_at_rest() {
    let (host, mut clock) = clicks_host();
    secondary(host, INSIDE, &mut clock);
    settle(host, &mut clock);
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "no timer");
    assert!(!framebind_host_frame(host, clock.next()));
    framebind_host_destroy(host);
}
