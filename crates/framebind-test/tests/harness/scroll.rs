//! Wheel steps and trackpad scrolls, in dp.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{Axis, AxisScroll, BuildCx, Role, Semantics};
use framebind_test::TestApp;

use crate::support::{item, screen};

type Log = Rc<RefCell<Vec<AxisScroll>>>;

/// A 200 by 300 dp area at (50, 100) dp that takes scroll input along both axes and records
/// what its handler gets.
fn recorder() -> (TestApp, Log) {
    let log = Log::default();
    let l = log.clone();
    let app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let area = item(
                cx,
                Semantics {
                    role: Role::Group,
                    ..Semantics::default()
                },
                (50.0, 100.0),
                (200.0, 300.0),
            );
            cx.on_scroll_input(area, Axis::Both, move |s| {
                l.borrow_mut().push(s);
                true
            });
            screen(cx, &[area])
        }
    });
    (app, log)
}

fn seen(log: &Log) -> Vec<AxisScroll> {
    log.borrow().clone()
}

#[test]
fn wheel_sends_one_step() {
    let (mut app, log) = recorder();
    app.wheel((100.0, 200.0), (0.0, -40.0));
    assert_eq!(seen(&log), [AxisScroll::Step { delta_dp: -40.0 }]);
}

#[test]
fn a_wheel_lands_where_dp_says() {
    let (mut app, log) = recorder();
    app.wheel((20.0, 200.0), (0.0, -40.0));
    assert_eq!(seen(&log), [], "left of the area: nothing takes it");
    app.wheel((60.0, 110.0), (0.0, -40.0));
    assert_eq!(seen(&log).len(), 1, "inside it");
}

#[test]
fn a_wheel_draws_one_frame_after_the_step() {
    let (mut app, _log) = recorder();
    let before = app.now_ns();
    app.wheel((100.0, 200.0), (0.0, -40.0));
    assert_eq!(app.now_ns() - before, framebind_test::FRAME_NS);
}

#[test]
fn trackpad_scroll_sends_begin_updates_end() {
    let (mut app, log) = recorder();
    let deltas = [(0.0, -10.0), (0.0, -20.0), (0.0, -30.0)];
    app.trackpad_scroll((100.0, 200.0), &deltas, (0.0, -1_500.0));
    assert_eq!(
        seen(&log),
        [
            AxisScroll::Begin { delta_dp: -10.0 },
            AxisScroll::Update { delta_dp: -10.0 },
            AxisScroll::Update { delta_dp: -20.0 },
            AxisScroll::Update { delta_dp: -30.0 },
            AxisScroll::End {
                velocity_dp: -1_500.0
            },
        ]
    );
}

#[test]
fn a_trackpad_scroll_puts_a_frame_between_moves() {
    let (mut app, _log) = recorder();
    let before = app.now_ns();
    let deltas = [(0.0, -10.0), (0.0, -20.0), (0.0, -30.0)];
    app.trackpad_scroll((100.0, 200.0), &deltas, (0.0, 0.0));
    assert_eq!(app.now_ns() - before, 3 * framebind_test::FRAME_NS);
}

#[test]
fn a_horizontal_trackpad_scroll_goes_along_x() {
    let (mut app, log) = recorder();
    app.trackpad_scroll((100.0, 200.0), &[(25.0, 0.0)], (800.0, 0.0));
    assert_eq!(
        seen(&log),
        [
            AxisScroll::Begin { delta_dp: 25.0 },
            AxisScroll::Update { delta_dp: 25.0 },
            AxisScroll::End { velocity_dp: 800.0 },
        ]
    );
}

#[test]
#[should_panic(expected = "a trackpad scroll needs at least one move")]
fn a_trackpad_scroll_with_no_moves_panics() {
    let (mut app, _log) = recorder();
    app.trackpad_scroll((100.0, 200.0), &[], (0.0, 0.0));
}
