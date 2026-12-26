//! Taps, secondary clicks, drags and long presses, in dp.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{Axis, BuildCx, LONG_PRESS_MS, Role, Semantics};
use framebind_test::{Finder, TestApp};

use crate::support::{item, screen};

type Log = Rc<RefCell<Vec<String>>>;

/// A "Target" button at (20, 100) dp, 120 by 48 dp, away from the origin so a tap that skips
/// the scale lands elsewhere. It logs its taps, long presses and secondary clicks, and its
/// double taps when `double` is set. Below it, a 300 dp tall pan area logs the phases of its
/// pan.
fn target(double: bool) -> (TestApp, Log) {
    let log = Log::default();
    let l = log.clone();
    let app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let semantics = Semantics {
                role: Role::Button,
                label: Some("Target".to_owned()),
                ..Semantics::default()
            };
            let button = item(cx, semantics, (20.0, 100.0), (120.0, 48.0));
            let on_tap = l.clone();
            cx.on_tap(button, move || on_tap.borrow_mut().push("tap".to_owned()));
            let on_long = l.clone();
            cx.on_long_press(button, move || {
                on_long.borrow_mut().push("long press".to_owned())
            });
            let on_secondary = l.clone();
            cx.on_secondary_click_at(button, move |x, y| {
                on_secondary
                    .borrow_mut()
                    .push(format!("secondary {x:.0} {y:.0}"))
            });
            if double {
                let on_double = l.clone();
                cx.on_double_tap_at(button, move |_, _| {
                    on_double.borrow_mut().push("double tap".to_owned())
                });
            }
            let area = item(cx, Semantics::default(), (0.0, 300.0), (393.0, 300.0));
            let on_pan = l.clone();
            cx.on_pan(area, Axis::Vertical, move |e| {
                on_pan.borrow_mut().push(format!("pan {:?}", e.phase))
            });
            screen(cx, &[button, area])
        }
    });
    (app, log)
}

fn entries(log: &Log) -> Vec<String> {
    log.borrow().clone()
}

#[test]
fn a_tap_on_a_label_runs_its_handler() {
    let (mut app, log) = target(false);
    app.tap(&Finder::label("Target"));
    assert_eq!(entries(&log), ["tap"]);
}

#[test]
fn tap_at_lands_where_dp_says() {
    let (mut app, log) = target(false);
    app.tap_at(25.0, 105.0);
    assert_eq!(entries(&log), ["tap"], "inside the button");
    app.tap_at(25.0, 160.0);
    assert_eq!(entries(&log), ["tap"], "below it: nothing more");
}

#[test]
fn a_tap_draws_no_frame() {
    let (mut app, _log) = target(false);
    let before = app.now_ns();
    app.tap(&Finder::label("Target"));
    assert_eq!(
        app.now_ns() - before,
        30_000_000,
        "the clock moved by the hold only"
    );
}

#[test]
fn two_taps_stay_two_taps() {
    let (mut app, log) = target(true);
    app.tap(&Finder::label("Target"));
    app.tap(&Finder::label("Target"));
    assert_eq!(entries(&log), ["tap", "tap"], "no double tap");
}

#[test]
fn double_tap_runs_the_double_tap_handler() {
    let (mut app, log) = target(true);
    app.double_tap(&Finder::label("Target"));
    assert_eq!(entries(&log), ["tap", "double tap"]);
}

#[test]
fn a_secondary_click_runs_its_handler() {
    let (mut app, log) = target(true);
    app.secondary_click(&Finder::label("Target"));
    assert_eq!(entries(&log), ["secondary 60 24"], "at the node's middle");
    app.tap(&Finder::label("Target"));
    assert_eq!(entries(&log), ["secondary 60 24", "tap"], "a tap is none");
}

#[test]
fn a_drag_starts_and_ends_one_pan() {
    let (mut app, log) = target(false);
    app.drag((200.0, 320.0), (200.0, 500.0), 6);
    let phases = entries(&log);
    assert_eq!(phases.first().map(String::as_str), Some("pan Start"));
    assert_eq!(phases.last().map(String::as_str), Some("pan End"));
    assert_eq!(phases.iter().filter(|p| *p == "pan Start").count(), 1);
    assert_eq!(phases.iter().filter(|p| *p == "pan End").count(), 1);
    assert!(
        phases.iter().any(|p| p == "pan Update"),
        "moves after the start are updates: {phases:?}"
    );
}

#[test]
#[should_panic(expected = "a drag needs at least one step")]
fn a_drag_with_no_steps_panics() {
    let (mut app, _log) = target(false);
    app.drag((200.0, 320.0), (200.0, 500.0), 0);
}

#[test]
fn long_press_fires_the_handler_not_the_tap() {
    let (mut app, log) = target(false);
    app.long_press(&Finder::label("Target"));
    assert_eq!(entries(&log), ["long press"]);
}

#[test]
fn long_press_waits_past_the_public_constant() {
    let (mut app, _log) = target(false);
    let before = app.now_ns();
    app.long_press(&Finder::label("Target"));
    let held_ms = (app.now_ns() - before) / 1_000_000;
    assert!(
        held_ms > i64::from(LONG_PRESS_MS),
        "held {held_ms} ms, a long press takes {LONG_PRESS_MS} ms"
    );
}

#[test]
#[should_panic(expected = "no node with label \"Missing\"")]
fn a_tap_on_a_missing_node_panics() {
    let (mut app, _log) = target(false);
    app.tap(&Finder::label("Missing"));
}

#[test]
#[should_panic(expected = "the node with label \"Flat\" has no size on screen to touch")]
fn tapping_a_node_with_no_size_panics() {
    let mut app = TestApp::new(|| {
        |cx: &mut BuildCx| {
            let semantics = Semantics {
                role: Role::Button,
                label: Some("Flat".to_owned()),
                ..Semantics::default()
            };
            let flat = item(cx, semantics, (20.0, 100.0), (0.0, 0.0));
            screen(cx, &[flat])
        }
    });
    app.tap(&Finder::label("Flat"));
}
