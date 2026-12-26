//! A field inside a scaled subtree: its selection menu sits by the selection as it is drawn.

use framebind_core::{BuildCx, EditBuffer, ElementId, Transform, View};

use super::{LINE_BOTTOM, at, gap, harness};
use crate::{column, text_field};

/// A 400 × 800 dp holder bound to `transform`, with a field `top` dp down it.
struct Held {
    transform: Transform,
    top: f32,
    field: crate::TextField,
}

impl View for Held {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let holder = cx.element();
        let transform = self.transform;
        cx.bind_transform(holder, move || transform);
        let content = column((gap(self.top), self.field)).build(cx);
        cx.set_children(holder, &[content]);
        holder
    }
}

/// The menu's box (dp, as drawn) after a long press on "hello" in a field of "hello world" `top`
/// dp down a holder bound to `transform`, the press at `map` of its place without the transform.
fn menu_box(transform: Transform, top: f32, map: impl Fn(f32) -> f32) -> [f32; 4] {
    let mut h = harness(400.0, EditBuffer::new("hello world"), move |buffer| Held {
        transform,
        top,
        field: text_field(buffer),
    });
    // The field is 44 dp tall: the text's line is in its middle.
    let (x, y) = (map(at("hello world", 2)), map(top + 22.0));
    h.hold(x, y, 100);
    h.lift(x, y);
    assert_eq!(h.selection(), 0..5);
    h.menu_box()
}

/// `a` is `k` times `b`, to a hundredth of a dp.
fn assert_times(a: [f32; 4], k: f32, b: [f32; 4]) {
    for i in 0..4 {
        assert!(
            (a[i] - k * b[i]).abs() < 0.05,
            "{i}: {a:?} against {k} times {b:?}"
        );
    }
}

#[test]
fn the_menu_sits_by_the_drawn_selection() {
    let plain = menu_box(Transform::IDENTITY, 300.0, |v| v);
    // Half size about the holder's top-left: every length and place is half.
    let half = menu_box(Transform::scale_about(0.5, (0.0, 0.0)), 300.0, |v| v / 2.0);
    assert_times(half, 0.5, plain);
}

#[test]
fn the_menu_goes_below_without_drawn_room() {
    // Unscaled there is no room above the selection (the menu goes below it). Twice the size
    // about the top-left, the menu is drawn twice as tall and the room above is twice as little:
    // it still goes below, where a menu measured in unscaled dp would find room above.
    let plain = menu_box(Transform::IDENTITY, 40.0, |v| v);
    let double = menu_box(Transform::scale_about(2.0, (0.0, 0.0)), 40.0, |v| v * 2.0);
    assert_times(double, 2.0, plain);
}

#[test]
fn an_unscaled_holders_menu_is_where_it_was() {
    let plain = menu_box(Transform::IDENTITY, 300.0, |v| v);
    assert_eq!(menu_box(Transform::scale(1.0), 300.0, |v| v), plain);
}

/// The selection of "hello brave world" after "hello" is selected by a long press and its end
/// handle is dragged to the end of "hello br", in a field 300 dp down a holder bound to
/// `transform`; every point of the touches is `map` of its place without the transform.
fn dragged_selection(transform: Transform, map: impl Fn(f32) -> f32) -> std::ops::Range<usize> {
    const TEXT: &str = "hello brave world";
    let mut h = harness(400.0, EditBuffer::new(TEXT), move |buffer| Held {
        transform,
        top: 300.0,
        field: text_field(buffer),
    });
    let (x, y) = (map(at(TEXT, 2)), map(324.0));
    h.hold(x, y, 100);
    h.lift(x, y);
    assert_eq!(h.selection(), 0..5);
    // The end handle hangs from the selection's end; grabbed 11 dp to the right of its tip and
    // 28 dp below it (the touch box is wider and deeper than the teardrop).
    let tip = (at(TEXT, 5), 300.0 + LINE_BOTTOM);
    let to = (at(TEXT, 8), tip.1);
    h.drag(
        (map(tip.0 + 11.0), map(tip.1 + 28.0)),
        (map(to.0 + 11.0), map(to.1 + 28.0)),
    );
    h.selection()
}

#[test]
fn a_handle_follows_the_finger_when_scaled() {
    let plain = dragged_selection(Transform::IDENTITY, |v| v);
    assert_eq!(plain, 0..8);
    let half = dragged_selection(Transform::scale_about(0.5, (0.0, 0.0)), |v| v / 2.0);
    assert_eq!(half, plain);
}
