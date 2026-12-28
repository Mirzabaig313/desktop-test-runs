//! The pan's distances are in screen dp, and the row divides them by the scale it is drawn at.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::testing;
use framebind_core::{
    App, BuildCx, Dimension, LayoutStyle, Offsets, PointerEvent, PointerPhase, Position, Transform,
    View, Visual,
};
use framebind_render::color::to_linear_premul;

use super::{MS, ROW_FILL, painter};
use crate::{SwipeEdge, swipe_row};

/// A swipe row in a 400 x 100 dp holder with `transform`, and whether its action ran.
fn app_in(transform: Transform) -> (App, Rc<Cell<bool>>) {
    let swiped = Rc::new(Cell::new(false));
    let done = swiped.clone();
    let mut app = App::new(painter(), move || {
        let done = done.clone();
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let holder = cx.element();
            cx.bind_layout(holder, || LayoutStyle {
                position: Position::Absolute,
                inset: Offsets {
                    start: Some(0.0),
                    top: Some(0.0),
                    ..Offsets::default()
                },
                width: Dimension::Dp(400.0),
                height: Dimension::Dp(100.0),
                ..LayoutStyle::default()
            });
            cx.bind_transform(holder, move || transform);
            let content = |cx: &mut BuildCx| {
                let r = cx.element();
                cx.bind_layout(r, || LayoutStyle {
                    height: Dimension::Dp(100.0),
                    ..LayoutStyle::default()
                });
                cx.bind_visual(r, || Visual::default().background(ROW_FILL));
                r
            };
            let done = done.clone();
            let row = swipe_row(content)
                .on_swipe(SwipeEdge::Start, move || done.set(true))
                .build(cx);
            cx.set_children(holder, &[row]);
            cx.set_children(root, &[holder]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    (app, swiped)
}

/// The content's drawn x, in screen dp, after a drag from `from` to `to`. The move to `claim`
/// passes the slop.
fn content_x(transform: Transform, from: f32, claim: f32, to: f32) -> f32 {
    let (mut app, _) = app_in(transform);
    let mut at = |phase, x: f32, ms: i64| {
        app.pointer(PointerEvent::touch(phase, 0, x, 20.0, ms * MS));
    };
    at(PointerPhase::Down, from, 0);
    at(PointerPhase::Move, claim, 10);
    at(PointerPhase::Move, to, 20);
    app.frame(20 * MS);
    app.repaint_all();
    let frame = app.frame(36 * MS).expect("a frame");
    let fill = to_linear_premul(ROW_FILL);
    testing::instances(&frame.scene)
        .quads
        .iter()
        .find(|q| q.fill == fill)
        .map(|q| q.bounds[0])
        .expect("the content is drawn")
}

#[test]
fn a_swipe_row_follows_the_finger_when_scaled() {
    // 40 dp of screen since the claim.
    let half = Transform::scale_about(0.5, (0.0, 0.0));
    assert_eq!(content_x(half, 150.0, 140.0, 100.0), -40.0);
}

#[test]
fn an_unscaled_swipe_follows_the_finger() {
    for transform in [Transform::IDENTITY, Transform::scale(1.0)] {
        assert_eq!(content_x(transform, 150.0, 140.0, 100.0), -40.0);
    }
}

#[test]
fn a_swipe_row_follows_the_finger_when_enlarged() {
    let double = Transform::scale_about(2.0, (0.0, 0.0));
    assert_eq!(content_x(double, 150.0, 140.0, 100.0), -40.0);
}

/// Whether a flick at about 700 dp/s of screen commits. The row commits at 1,000 dp/s of its own.
fn flick_commits(transform: Transform) -> bool {
    let (mut app, swiped) = app_in(transform);
    let mut at = |phase, x: f32, ms: i64| {
        app.pointer(PointerEvent::touch(phase, 0, x, 20.0, ms * MS));
    };
    at(PointerPhase::Down, 150.0, 0);
    for (i, x) in [140.0, 130.0, 120.0, 110.0].into_iter().enumerate() {
        at(PointerPhase::Move, x, 14 * (i as i64 + 1));
    }
    at(PointerPhase::Up, 110.0, 56);
    for step in 1..=60 {
        app.frame((56 + 16 * step) * MS);
    }
    swiped.get()
}

#[test]
fn a_scaled_swipe_flick_is_judged_in_the_rows_dp() {
    // 700 dp/s on the screen is 1,400 dp/s of a row drawn at half size.
    let half = Transform::scale_about(0.5, (0.0, 0.0));
    assert!(flick_commits(half), "fast in the row's own dp");
    assert!(!flick_commits(Transform::IDENTITY), "too slow unscaled");
}
