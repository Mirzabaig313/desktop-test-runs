//! Pointer input inside a scaled subtree: a child is hit where it is drawn, a handler gets its
//! position in the element's own (laid out) dp, a pan's distances stay in screen dp, and a tree
//! with no scale hands handlers the same numbers as before a scale existed.

use std::cell::RefCell;
use std::rc::Rc;

use super::scale::app_with;
use super::{INK, body, down, mv, placed, up};
use crate::{
    App, Axis, BuildCx, EditBuffer, EditColors, EditGeometry, ElementId, PanEvent, Signal,
    Transform, signal,
};
use framebind_layout::Edges;
use framebind_render::color::Rgba;

const SCALE: f32 = 2.0;

type Log<T> = Rc<RefCell<Vec<T>>>;

/// A 100 × 100 dp child at (0, 0) of the 200 × 200 dp holder, with `bind` run on it.
fn child_with(
    bind: impl Fn(&mut BuildCx, ElementId) + 'static,
) -> impl Fn(&mut BuildCx) -> Vec<ElementId> {
    move |cx| {
        let e = cx.element();
        cx.bind_layout(e, || placed(0.0, 0.0, 100.0, 100.0));
        bind(cx, e);
        vec![e]
    }
}

/// An app whose holder is scaled by `transform`, and the positions its child's `on_tap_at` got.
fn tap_app(transform: Transform, scale: f32) -> (App, Log<(f32, f32)>) {
    let got: Log<(f32, f32)> = Rc::default();
    let g = got.clone();
    let child = child_with(move |cx, e| {
        let g = g.clone();
        cx.on_tap_at(e, move |x, y| g.borrow_mut().push((x, y)));
    });
    let mut app = app_with(scale, Some(transform), child);
    app.frame(0).expect("a frame");
    (app, got)
}

/// A tap at (`x`, `y`) dp, in the viewport at `scale` px per dp.
fn tap(app: &mut App, scale: f32, x: f32, y: f32) {
    app.pointer(down(0, x * scale, y * scale));
    app.pointer(up(0, x * scale, y * scale));
}

#[test]
fn a_tap_where_a_child_is_drawn_reaches_it() {
    let (mut app, got) = tap_app(Transform::scale(0.5), SCALE);
    // Laid out at (0, 0, 100, 100); drawn at (50, 50, 50, 50) about the holder's centre.
    tap(&mut app, SCALE, 75.0, 75.0);
    assert_eq!(got.borrow().len(), 1);
}

#[test]
fn a_tap_on_laid_out_space_misses_it() {
    let (mut app, got) = tap_app(Transform::scale(0.5), SCALE);
    // Inside the laid-out box, outside the drawn one.
    tap(&mut app, SCALE, 25.0, 25.0);
    assert!(got.borrow().is_empty(), "{:?}", got.borrow());
    // Past the drawn edge, inside the width it is laid out with.
    tap(&mut app, SCALE, 120.0, 75.0);
    assert!(got.borrow().is_empty(), "{:?}", got.borrow());
}

#[test]
fn a_tap_handler_gets_the_position_in_layout_dp() {
    let (mut app, got) = tap_app(Transform::scale(0.5), SCALE);
    tap(&mut app, SCALE, 75.0, 90.0);
    // The child is drawn at (50, 50) at half size: 25 dp from its edge is 50 dp of its own.
    assert_eq!(*got.borrow(), [(50.0, 80.0)]);
}

#[test]
fn a_nested_scale_divides_by_both() {
    let got: Log<(f32, f32)> = Rc::default();
    let g = got.clone();
    let mut app = app_with(SCALE, Some(Transform::scale(0.5)), move |cx| {
        let middle = cx.element();
        cx.bind_layout(middle, || placed(0.0, 0.0, 100.0, 100.0));
        cx.bind_transform(middle, || Transform::scale_about(0.5, (0.0, 0.0)));
        let leaf = cx.element();
        cx.bind_layout(leaf, || placed(0.0, 0.0, 100.0, 100.0));
        let g = g.clone();
        cx.on_tap_at(leaf, move |x, y| g.borrow_mut().push((x, y)));
        cx.set_children(middle, &[leaf]);
        vec![middle]
    });
    app.frame(0).expect("a frame");
    // The middle box is drawn at (50, 50, 50, 50); its leaf at a quarter size from (50, 50).
    tap(&mut app, SCALE, 62.5, 70.0);
    assert_eq!(*got.borrow(), [(50.0, 80.0)]);
}

#[test]
fn a_translation_under_a_scale_still_hits_where_drawn() {
    let (mut app, got) = tap_app(Transform::scale(0.5).then_translate(40.0, 0.0), SCALE);
    // Drawn at (50 + 40, 50, 50, 50): the translation is the holder's own, not scaled by it.
    tap(&mut app, SCALE, 65.0, 75.0);
    assert!(got.borrow().is_empty(), "left of the drawn box");
    tap(&mut app, SCALE, 115.0, 75.0);
    assert_eq!(*got.borrow(), [(50.0, 50.0)]);
}

#[test]
fn a_long_press_gets_layout_dp() {
    let got: Log<(f32, f32)> = Rc::default();
    let g = got.clone();
    let child = child_with(move |cx, e| {
        let g = g.clone();
        cx.on_long_press_at(e, move |x, y| g.borrow_mut().push((x, y)));
    });
    let mut app = app_with(SCALE, Some(Transform::scale(0.5)), child);
    app.frame(0).expect("a frame");
    let (x, y) = (75.0 * SCALE, 90.0 * SCALE);
    app.pointer(down(0, x, y));
    app.frame(1_000_000_000);
    assert_eq!(*got.borrow(), [(50.0, 80.0)]);
}

/// A text of one line in an editor, in the holder: its caret offset after a tap at (`x`, `y`)
/// dp (the point of a `transform`ed holder, which the caller maps).
fn tapped_caret(transform: Transform, at: (f32, f32)) -> usize {
    let buffer = super::slot::<Signal<EditBuffer>>();
    let made = buffer.clone();
    let mut app = app_with(SCALE, Some(transform), move |cx| {
        let text = signal(EditBuffer::new("hello world, hello"));
        made.set(Some(text));
        let editor = cx.text(String::new, body);
        cx.bind_layout(editor, || placed(10.0, 20.0, 150.0, 24.0));
        let editable = cx.editable(
            editor,
            text,
            || false,
            || true,
            || EditColors::new(INK, Rgba(0, 0, 255, 90), INK),
        );
        cx.on_tap_at(editor, move |x, y| {
            if let Some(byte) = editable.offset_at(x, y) {
                text.update(|b| b.set_caret(byte));
            }
        });
        vec![editor]
    });
    app.frame(0).expect("a frame");
    tap(&mut app, SCALE, at.0, at.1);
    let text = super::take(&buffer);
    app.update(move || text.with(EditBuffer::focus))
}

#[test]
fn a_scaled_field_tap_sets_the_caret() {
    // A point 40 dp into the text, on its line, as laid out.
    let unscaled = tapped_caret(Transform::IDENTITY, (50.0, 32.0));
    assert!(
        (1..18).contains(&unscaled),
        "the caret is inside the text: {unscaled}"
    );
    // The same point drawn at half size about the holder's centre (100, 100).
    let scaled = tapped_caret(Transform::scale(0.5), (75.0, 66.0));
    assert_eq!(scaled, unscaled);
}

/// The pan events a child of a holder bound to `transform` got, for a finger that goes down at
/// (`from`) and moves to (`to`), both in dp.
fn pans(transform: Transform, from: (f32, f32), to: (f32, f32)) -> Vec<PanEvent> {
    let got: Log<PanEvent> = Rc::default();
    let g = got.clone();
    let child = child_with(move |cx, e| {
        let g = g.clone();
        cx.on_pan(e, Axis::Both, move |event| g.borrow_mut().push(event));
    });
    let mut app = app_with(SCALE, Some(transform), child);
    app.frame(0).expect("a frame");
    app.pointer(down(0, from.0 * SCALE, from.1 * SCALE));
    for i in 1..=4 {
        let t = i as f32 / 4.0;
        let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        app.pointer(mv(0, x * SCALE, y * SCALE));
    }
    app.pointer(up(0, to.0 * SCALE, to.1 * SCALE));
    got.take()
}

#[test]
fn a_scaled_pan_keeps_screen_distances() {
    let events = pans(Transform::scale(0.5), (60.0, 60.0), (100.0, 60.0));
    let update = events
        .iter()
        .rev()
        .find(|e| e.phase == crate::PanPhase::Update)
        .expect("an update");
    // The finger moved 40 dp on the screen; the distances are not divided by the scale.
    assert_eq!((update.dx, update.dy), (40.0, 0.0));
    // Its position is where it is on the child, in the child's own dp: (100 - 50) / 0.5.
    assert_eq!((update.x, update.y), (100.0, 20.0));
    // What a widget divides the distances by to follow the finger.
    assert_eq!(update.zoom, 0.5);
}

#[test]
fn at_zoom_one_a_pan_is_what_it_was() {
    for transform in [Transform::IDENTITY, Transform::scale(1.0)] {
        let events = pans(transform, (60.0, 60.0), (100.0, 60.0));
        let last = events.last().expect("events");
        assert_eq!((last.dx, last.dy), (40.0, 0.0));
        assert_eq!((last.x, last.y), (100.0, 60.0));
        assert_eq!(last.zoom, 1.0);
    }
}

#[test]
fn at_zoom_one_positions_are_pointer_minus_origin() {
    // A frame whose origin is not exact in `f32`, at a density that is not a whole number: the
    // position is the pointer's dp minus 5.3, in that arithmetic.
    let scale = 3.25;
    for transform in [Transform::IDENTITY, Transform::scale(1.0)] {
        let got: Log<(f32, f32)> = Rc::default();
        let g = got.clone();
        let mut app = app_with(scale, Some(transform), move |cx| {
            let e = cx.element();
            cx.bind_layout(e, || placed(5.3, 7.7, 100.0, 100.0));
            let g = g.clone();
            cx.on_tap_at(e, move |x, y| g.borrow_mut().push((x, y)));
            vec![e]
        });
        app.frame(0).expect("a frame");
        tap(&mut app, scale, 20.0, 30.0);
        let expected = (20.0_f32 - 5.3_f32, 30.0_f32 - 7.7_f32);
        assert_eq!(*got.borrow(), [expected]);
    }
}

#[test]
fn at_zoom_one_hit_boxes_are_unchanged() {
    // The holder's centre is (100, 100): the child's box moves there and back under a scale of
    // 1, which must not move its hit box by a bit.
    for transform in [Transform::IDENTITY, Transform::scale(1.0)] {
        let id = super::slot::<ElementId>();
        let made = id.clone();
        let mut app = app_with(3.25, Some(transform), move |cx| {
            let e = cx.element();
            cx.bind_layout(e, || placed(5.3, 7.7, 100.0, 100.0));
            made.set(Some(e));
            vec![e]
        });
        app.frame(0).expect("a frame");
        let b = app.hit_box(super::take(&id)).expect("painted");
        assert_eq!(b, (5.3, 7.7, 100.0, 100.0));
    }
}

/// The geometry an editor with 4 dp of padding at (10, 20) in the holder publishes with "hello"
/// selected, and its border box as drawn, when the holder is bound to `transform`.
fn editor_geometry(transform: Transform) -> (EditGeometry, (f32, f32, f32, f32)) {
    let made = super::slot::<(crate::Editable, ElementId)>();
    let m = made.clone();
    let mut app = app_with(SCALE, Some(transform), move |cx| {
        let text = signal(EditBuffer::new("hello world"));
        text.update(|b| b.select(0, 5));
        let editor = cx.text(String::new, body);
        cx.bind_layout(editor, || crate::LayoutStyle {
            padding: Edges::all(4.0),
            ..placed(10.0, 20.0, 150.0, 32.0)
        });
        let editable = cx.editable(
            editor,
            text,
            || false,
            || true,
            || EditColors::new(INK, Rgba(0, 0, 255, 90), INK),
        );
        m.set(Some((editable, editor)));
        vec![editor]
    });
    app.frame(0).expect("a frame");
    // The geometry is published after the paint that made it.
    app.frame(16_000_000);
    let (editable, editor) = super::take(&made);
    let geometry = app.update(move || editable.geometry().get_untracked());
    (geometry, app.hit_box(editor).expect("painted"))
}

#[test]
fn a_scaled_editors_geometry_says_where_drawn() {
    let (plain, plain_box) = editor_geometry(Transform::IDENTITY);
    let (scaled, scaled_box) = editor_geometry(Transform::scale(0.5));
    assert_eq!(plain.zoom, 1.0);
    assert_eq!(plain.window_origin, (plain_box.0, plain_box.1));
    // The caret and the selection stay in the editor's own dp.
    assert_eq!(scaled.caret, plain.caret);
    assert_eq!(scaled.selection_bounds, plain.selection_bounds);
    assert_eq!(scaled.line_height, plain.line_height);
    // Where the border box is drawn, with the padding as drawn, not as laid out.
    assert_eq!(scaled.zoom, 0.5);
    assert_eq!(scaled.window_origin, (scaled_box.0, scaled_box.1));
    assert_eq!(scaled.window_origin, (55.0, 60.0));
}
