//! `Flex::safe_area`: a box padded by `Env::safe_area` on top of its own padding, which
//! follows a change of the system bars or the keyboard with no rebuild.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::testing::AppCounts;
use framebind_core::{App, BuildCx, Edges, View};

use super::{FRAME_NS, app_at, assert_steady};
use crate::tests::{Slot, frame_of, probe};
use crate::{ColorRole, Flex, column, spacer, text};

const BARS: Edges = Edges {
    top: 24.0,
    end: 0.0,
    bottom: 48.0,
    start: 0.0,
};

/// A column of a line of text and a spacer under it, in `slots` (the text, then the spacer),
/// shaped by `shape`; `builds` counts the root's builds.
fn root(
    slots: [&Slot; 2],
    builds: &Rc<Cell<u32>>,
    shape: fn(Flex) -> Flex,
) -> impl FnOnce() -> Box<dyn View> + 'static {
    let (line, rest) = (slots[0].clone(), slots[1].clone());
    let builds = Rc::clone(builds);
    move || {
        Box::new(move |cx: &mut BuildCx| {
            builds.set(builds.get() + 1);
            let body = column((
                probe(text(|| "Hello".to_owned()), &line),
                probe(spacer(), &rest),
            ));
            shape(body).build(cx)
        })
    }
}

/// An app 400 × 800 dp at scale 1 over [`root`] shaped by `shape`, its text and spacer slots,
/// and its build count.
fn app_with(shape: fn(Flex) -> Flex) -> (App, Slot, Slot, Rc<Cell<u32>>) {
    let (line, rest) = (Slot::default(), Slot::default());
    let builds = Rc::new(Cell::new(0));
    let app = app_at(400, 1.0, root([&line, &rest], &builds, shape));
    (app, line, rest, builds)
}

/// The bottom edge of the slot's box, in dp.
fn bottom_of(app: &App, slot: &Slot) -> f32 {
    let f = frame_of(app, slot);
    f.y + f.h
}

#[test]
fn safe_area_pads_by_the_env() {
    let (mut app, line, rest, _) = app_with(Flex::safe_area);
    app.set_safe_area(BARS);
    app.frame(FRAME_NS).expect("the new area relays out");
    let top = frame_of(&app, &line);
    assert_eq!((top.x, top.y), (0.0, 24.0), "under the top bar");
    assert_eq!(bottom_of(&app, &rest), 800.0 - 48.0, "above the bottom bar");
}

#[test]
fn safe_area_adds_to_the_static_padding() {
    let area = Edges {
        top: 24.0,
        end: 6.0,
        bottom: 48.0,
        start: 10.0,
    };
    // Either order of the two calls gives the same box.
    let shapes: [fn(Flex) -> Flex; 2] = [
        |f| f.padding(8.0).safe_area(),
        |f| f.safe_area().padding(8.0),
    ];
    for shape in shapes {
        let (mut app, line, rest, _) = app_with(shape);
        app.set_safe_area(area);
        app.frame(FRAME_NS).expect("the new area relays out");
        let top = frame_of(&app, &line);
        assert_eq!((top.x, top.y), (18.0, 32.0), "the area and the padding");
        assert_eq!(top.w, 400.0 - 18.0 - 14.0, "both sides");
        assert_eq!(bottom_of(&app, &rest), 800.0 - 56.0, "the bottom too");
    }
}

#[test]
fn safe_area_change_relays_out_without_rebuild() {
    let (mut app, line, _, builds) = app_with(Flex::safe_area);
    app.set_safe_area(BARS);
    app.frame(FRAME_NS).expect("the new area relays out");
    let nodes = AppCounts::of(&app).live_reactive_nodes;
    // The keyboard opens: the bottom grows.
    app.set_safe_area(Edges {
        bottom: 300.0,
        top: 30.0,
        ..BARS
    });
    app.frame(2 * FRAME_NS).expect("the keyboard relays out");
    assert_eq!(frame_of(&app, &line).y, 30.0, "the box follows the area");
    assert_eq!(builds.get(), 1, "built once");
    assert_eq!(
        AppCounts::of(&app).live_reactive_nodes,
        nodes,
        "no reactive node made"
    );
}

#[test]
fn a_box_without_safe_area_ignores_it() {
    let (mut app, line, rest, _) = app_with(|f| f.padding(8.0));
    let layouts = AppCounts::of(&app).layout_passes;
    app.set_safe_area(BARS);
    let _ = app.frame(FRAME_NS);
    assert_eq!(
        AppCounts::of(&app).layout_passes,
        layouts,
        "nothing laid out again"
    );
    let top = frame_of(&app, &line);
    assert_eq!((top.x, top.y), (8.0, 8.0), "its own padding only");
    assert_eq!(bottom_of(&app, &rest), 800.0 - 8.0);
}

#[test]
fn a_safe_area_root_at_rest_allocates_nothing() {
    let (mut app, _, _, _) = app_with(|f| f.safe_area().background(ColorRole::Background));
    app.set_safe_area(BARS);
    app.frame(FRAME_NS).expect("the new area relays out");
    assert_steady(&mut app);
}

/// The doc's warning, pinned: each box that has `safe_area` adds the whole area, so a box
/// inside another counts the bars twice. Frames are relative to the parent, so the inner box
/// sits one area in and its line one more area in.
#[test]
fn a_nested_safe_area_counts_the_bars_twice() {
    let (inner, line) = (Slot::default(), Slot::default());
    let (i, l) = (inner.clone(), line.clone());
    let mut app = app_at(400, 1.0, move || {
        let body = column((probe(text("Hello"), &l),)).safe_area().grow(1.0);
        column((probe(body, &i),)).safe_area()
    });
    app.set_safe_area(BARS);
    app.frame(FRAME_NS).expect("the new area relays out");
    let (inner_box, inner_line) = (frame_of(&app, &inner), frame_of(&app, &line));
    assert_eq!(inner_box.y, 24.0, "the outer box's area");
    assert_eq!(inner_line.y, 24.0, "the inner box's area, again");
    assert_eq!(
        inner_box.h,
        800.0 - 24.0 - 48.0,
        "the inner box fills the outer's room"
    );
    assert_eq!(inner_box.y + inner_line.y, 2.0 * 24.0, "the top bar twice");
}
