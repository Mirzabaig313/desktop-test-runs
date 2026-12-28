//! `bind_transform` draws a good transform as given and clamps a bad one.

use std::cell::Cell;
use std::rc::Rc;

use super::scale::build_app;
use crate::{App, BuildCx, ElementId, MAX_DP, MAX_TRANSFORM_SCALE, Transform};

type Box4 = (f32, f32, f32, f32);

/// A 200 × 200 dp holder at (0, 0) bound to `given`, if any, with a 100 × 100 dp child at (0, 0).
fn app_and_child(given: Option<Transform>) -> (App, ElementId) {
    let made: Rc<Cell<Option<ElementId>>> = Rc::default();
    let m = made.clone();
    let bind = move |cx: &mut BuildCx, holder: ElementId| {
        if let Some(t) = given {
            cx.bind_transform(holder, move || t);
        }
    };
    let mut app = build_app(1.0, bind, move |cx| {
        let child = cx.element();
        cx.bind_layout(child, || super::placed(0.0, 0.0, 100.0, 100.0));
        m.set(Some(child));
        vec![child]
    });
    app.frame(0).expect("a frame");
    (app, made.get().expect("built"))
}

/// The child's box as drawn.
fn drawn(given: Transform) -> Option<Box4> {
    let (app, child) = app_and_child(Some(given));
    app.hit_box(child)
}

fn near(a: Box4, b: Box4) -> bool {
    [a.0 - b.0, a.1 - b.1, a.2 - b.2, a.3 - b.3]
        .iter()
        .all(|d| d.abs() < 1e-3)
}

#[test]
fn a_valid_transform_is_drawn_whole() {
    let given = Transform::scale_about(0.9, (0.25, 1.0)).then_translate(3.0, -4.0);
    let box4 = drawn(given).expect("drawn");
    // The pivot is (50, 200) on the holder: 0 goes to 50 + 0.9 * (0 - 50) + 3 and 200 + 0.9 * (0 -
    // 200) - 4.
    assert!(near(box4, (8.0, 16.0, 90.0, 90.0)), "{box4:?}");
}

#[test]
fn a_translation_is_drawn_unscaled() {
    assert_eq!(
        drawn(Transform::translate(3.0, -4.0)),
        Some((3.0, -4.0, 100.0, 100.0))
    );
}

#[test]
fn a_translation_is_clamped_and_nan_is_zero() {
    let box4 = drawn(Transform::translate(f32::NAN, 1e30)).expect("drawn");
    assert_eq!(box4, (0.0, MAX_DP, 100.0, 100.0));
}

#[test]
fn an_infinite_translation_is_zero() {
    let box4 = drawn(Transform::translate(f32::INFINITY, f32::NEG_INFINITY)).expect("drawn");
    assert_eq!(box4, (0.0, 0.0, 100.0, 100.0));
}

#[test]
fn a_nan_scale_draws_it_unscaled() {
    assert_eq!(
        drawn(Transform::scale(f32::NAN)),
        drawn(Transform::IDENTITY)
    );
    assert_eq!(
        drawn(Transform::scale(f32::NAN)),
        Some((0.0, 0.0, 100.0, 100.0))
    );
}

#[test]
fn a_negative_scale_draws_nothing() {
    assert_eq!(drawn(Transform::scale(-1.0)), None);
    assert_eq!(drawn(Transform::scale(f32::NEG_INFINITY)), None);
}

#[test]
fn a_zero_scale_draws_nothing() {
    assert_eq!(drawn(Transform::scale(0.0)), None);
}

#[test]
fn a_large_scale_draws_at_the_maximum() {
    // About the holder's centre: 0 goes to 100 + 8 * (0 - 100).
    let at_max = (-700.0, -700.0, 800.0, 800.0);
    assert_eq!(MAX_TRANSFORM_SCALE, 8.0);
    assert_eq!(drawn(Transform::scale(100.0)), Some(at_max));
    assert_eq!(drawn(Transform::scale(f32::INFINITY)), Some(at_max));
}

#[test]
fn a_nan_pivot_is_the_centre() {
    let box4 = drawn(Transform::scale_about(0.5, (f32::NAN, f32::NAN)));
    assert_eq!(box4, drawn(Transform::scale(0.5)));
    assert_eq!(box4, Some((50.0, 50.0, 50.0, 50.0)));
}

#[test]
fn a_pivot_above_one_is_one() {
    // The bottom right corner stays: 0 goes to 200 + 0.5 * (0 - 200).
    let box4 = drawn(Transform::scale_about(0.5, (2.0, f32::INFINITY)));
    assert_eq!(box4, Some((100.0, 100.0, 50.0, 50.0)));
}

#[test]
fn a_negative_pivot_is_zero() {
    let box4 = drawn(Transform::scale_about(0.5, (-0.5, f32::NEG_INFINITY)));
    assert_eq!(box4, Some((0.0, 0.0, 50.0, 50.0)));
}

/// Gives `bad` to the tree straight, past the clamp of the binding.
fn drawn_after_given_directly(bad: Transform) -> Option<Box4> {
    let holder: Rc<Cell<Option<ElementId>>> = Rc::default();
    let h = holder.clone();
    let child: Rc<Cell<Option<ElementId>>> = Rc::default();
    let c = child.clone();
    let mut app = build_app(
        1.0,
        move |_, e| h.set(Some(e)),
        move |cx| {
            let e = cx.element();
            cx.bind_layout(e, || super::placed(0.0, 0.0, 100.0, 100.0));
            c.set(Some(e));
            vec![e]
        },
    );
    app.frame(0).expect("a frame");
    app.set_transform_directly(holder.get().expect("built"), bad);
    // It clamps to the one it replaced, so no frame is due.
    app.frame(16_000_000);
    app.hit_box(child.get().expect("built"))
}

#[test]
fn the_tree_clamps_a_transform_it_is_given() {
    let mut bad = Transform::scale_about(0.5, (f32::NAN, 2.0));
    bad.dx = f32::NAN;
    bad.dy = 1e30;
    // The pivot is (100, 200). 0 goes to 100 + 0.5 * (0 - 100) in x, and to 200 + 0.5 * (0 - 200) +
    // MAX_DP in y.
    let box4 = drawn_after_given_directly(bad).expect("drawn");
    assert_eq!((box4.0, box4.2, box4.3), (50.0, 50.0, 50.0));
    assert_eq!(box4.1, 100.0 + MAX_DP);
}

#[test]
fn the_tree_draws_a_given_nan_scale_unscaled() {
    let bad = Transform::scale(f32::NAN);
    assert_eq!(
        drawn_after_given_directly(bad),
        Some((0.0, 0.0, 100.0, 100.0))
    );
}
