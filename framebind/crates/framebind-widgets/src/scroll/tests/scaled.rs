//! A scroll view inside a scaled subtree follows the finger: the pan's distances are in screen
//! dp, and the view divides them by the scale it is drawn at.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::testing;
use framebind_core::{
    App, BuildCx, Dimension, LayoutStyle, Offsets, PointerEvent, PointerPhase, Position, Signal,
    Transform, View, signal,
};
use framebind_render::color::to_linear_premul;

use super::{Log, MS, ROW_FILL, list_row, painter};
use crate::scroll_view;

/// A 400 × 800 dp holder at the window's top-left bound to `transform`, with a scroll view over
/// twenty rows of 100 dp, and the view's offset.
fn app_in(transform: Transform) -> (App, Signal<f32>) {
    let log: Log = Log::default();
    let slot: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let made = slot.clone();
    let mut app = App::new(painter(), move || {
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
                height: Dimension::Dp(800.0),
                ..LayoutStyle::default()
            });
            cx.bind_transform(holder, move || transform);
            let rows: Vec<_> = (0..20).map(|i| list_row(i, &log, false)).collect();
            let offset = signal(0.0_f32);
            made.set(Some(offset));
            let view = scroll_view(rows).offset(offset).build(cx);
            cx.set_children(holder, &[view]);
            cx.set_children(root, &[holder]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    (app, slot.get().expect("built"))
}

/// The drawn y (screen dp) of the topmost row that shows after a finger goes down at y = 300, is
/// claimed at 290 and moves to 200.
fn first_row_top(transform: Transform) -> f32 {
    let (mut app, _) = app_in(transform);
    let mut at = |phase, y: f32, ms: i64| {
        app.pointer(PointerEvent::touch(phase, 0, 100.0, y, ms * MS));
    };
    at(PointerPhase::Down, 300.0, 0);
    at(PointerPhase::Move, 290.0, 10);
    at(PointerPhase::Move, 200.0, 20);
    app.frame(20 * MS);
    app.repaint_all();
    let frame = app.frame(36 * MS).expect("a frame");
    let fill = to_linear_premul(ROW_FILL);
    testing::instances(&frame.scene)
        .quads
        .iter()
        .filter(|q| q.fill == fill)
        .map(|q| q.bounds[1])
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn a_scroll_view_follows_the_finger_when_scaled() {
    // The finger moved 90 dp since the claim; half size about the top-left, the rows follow it:
    // row 0 (drawn 50 dp tall) is wholly above the view, and row 1 starts at 50 - 90.
    let half = Transform::scale_about(0.5, (0.0, 0.0));
    assert_eq!(first_row_top(half), -40.0);
}

#[test]
fn an_unscaled_scroll_follows_the_finger() {
    for transform in [Transform::IDENTITY, Transform::scale(1.0)] {
        assert_eq!(first_row_top(transform), -90.0);
    }
}

/// The offset (the view's own dp) a drag that ends in a flick settles at, in a holder bound to
/// `transform`: the finger goes down at `from`, is claimed 10 dp on, and moves 20 dp every 10 ms
/// times `stretch` for four steps, then lifts.
fn flung_offset(transform: Transform, from: f32, stretch: f32) -> f32 {
    let (mut app, offset) = app_in(transform);
    let mut at = |phase, y: f32, ms: i64| {
        app.pointer(PointerEvent::touch(phase, 0, 100.0, y, ms * MS));
    };
    at(PointerPhase::Down, from, 0);
    at(PointerPhase::Move, from - 10.0 * stretch, 10);
    let mut y = from - 10.0 * stretch;
    for step in 2..=5 {
        y -= 20.0 * stretch;
        at(PointerPhase::Move, y, 10 * step);
    }
    at(PointerPhase::Up, y, 50);
    let released = app.update(move || offset.get_untracked());
    for step in 1..=300 {
        app.frame((50 + 16 * step) * MS);
    }
    let settled = app.update(move || offset.get_untracked());
    assert!(
        settled > released + 50.0,
        "it flings on: {released} to {settled}"
    );
    settled
}

#[test]
fn a_scaled_scroll_flings_by_its_own_dp() {
    // The same finger as one that moves twice as far and twice as fast on an unscaled view:
    // the view's own dp, which a half scale draws half as long, are those of the unscaled one.
    let half = Transform::scale_about(0.5, (0.0, 0.0));
    let scaled = flung_offset(half, 300.0, 1.0);
    let doubled = flung_offset(Transform::IDENTITY, 600.0, 2.0);
    assert!((scaled - doubled).abs() < 1.0, "{scaled} against {doubled}");
}
