//! Counts, `assert_steady` and `assert_at_rest`.

use framebind_core::{
    BuildCx, Rgba, TextStyle, Visual, after, create_root_scope, frame_time, ticker,
};
use framebind_test::{FRAME_NS, TestApp};

use crate::support::{filled, placed, screen, width_app};

/// One box that `style` binds, over a screen.
fn bound_box(bind: impl FnOnce(&mut BuildCx, framebind_core::ElementId)) -> TestApp {
    TestApp::new(|| {
        |cx: &mut BuildCx| {
            let e = cx.element();
            bind(cx, e);
            screen(cx, &[e])
        }
    })
}

/// The frame's number, from the frame time.
fn frame_number() -> f32 {
    (frame_time().get() / FRAME_NS) as f32
}

#[test]
fn counts_read_the_apps_numbers() {
    let (app, _width) = width_app();
    let counts = app.counts();
    assert_eq!(counts.live_elements, 2, "the screen and its box");
    assert!(counts.layout_passes > 0);
}

#[test]
fn a_quiet_screen_is_steady() {
    let (mut app, _width) = width_app();
    app.assert_steady();
}

#[test]
fn a_quiet_screen_is_at_rest() {
    let (mut app, _width) = width_app();
    app.assert_at_rest();
}

#[test]
#[should_panic(expected = "no reactive node made")]
fn a_node_made_every_frame_is_not_steady() {
    let mut app = bound_box(|cx, e| {
        cx.bind_layout(e, || placed(0.0, 0.0, 10.0, 10.0));
        cx.bind_visual(e, || {
            // A root scope is never disposed, so each run adds nodes.
            frame_time().get();
            create_root_scope();
            filled()
        });
    });
    app.assert_steady();
}

#[test]
#[should_panic(expected = "nothing laid out again")]
fn a_layout_every_frame_is_not_steady() {
    let mut app = bound_box(|cx, e| {
        cx.bind_layout(e, || placed(0.0, 0.0, 10.0 + frame_number(), 10.0));
        cx.bind_visual(e, filled);
    });
    app.assert_steady();
}

#[test]
#[should_panic(expected = "the same scene, in the same room")]
fn a_scene_that_changes_is_not_steady() {
    let mut app = bound_box(|cx, e| {
        cx.bind_layout(e, || placed(0.0, 0.0, 10.0, 10.0));
        // A fill on every other frame: a quad comes and goes.
        cx.bind_visual(e, || {
            let fill = (frame_number() as u64).is_multiple_of(2);
            Visual::default().background(fill.then_some(Rgba(200, 200, 200, 255)))
        });
    });
    app.assert_steady();
}

#[test]
#[should_panic(expected = "nothing measured again")]
fn a_measure_every_frame_is_not_steady() {
    let mut app = TestApp::new(|| {
        |cx: &mut BuildCx| {
            let text = cx.text(
                || format!("Frame {}", frame_number()),
                || (TextStyle::default(), Rgba(0, 0, 0, 255)),
            );
            screen(cx, &[text])
        }
    });
    app.assert_steady();
}

#[test]
#[should_panic(expected = "asks for a next frame")]
fn a_frame_asking_for_another_is_not_steady() {
    let mut app = bound_box(|cx, e| {
        cx.bind_layout(e, || placed(0.0, 0.0, 10.0, 10.0));
        cx.bind_visual(e, filled);
        ticker(|_dt_ms| true).start();
    });
    app.assert_steady();
}

#[test]
#[should_panic(expected = "a frame is wanted at rest")]
fn assert_at_rest_fails_while_a_ticker_runs() {
    let mut app = bound_box(|cx, e| {
        cx.bind_layout(e, || placed(0.0, 0.0, 10.0, 10.0));
        cx.bind_visual(e, filled);
        ticker(|_dt_ms| true).start();
    });
    app.assert_at_rest();
}

#[test]
#[should_panic(expected = "a deadline is set at rest")]
fn assert_at_rest_fails_while_a_timer_waits() {
    let mut app = bound_box(|cx, e| {
        cx.bind_layout(e, || placed(0.0, 0.0, 10.0, 10.0));
        cx.bind_visual(e, filled);
        let _timer = after(60_000.0, || {});
    });
    app.assert_at_rest();
}
