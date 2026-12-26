//! The hit outset: an element's tap area can be larger than its drawn box. Checked through
//! taps and hovers on an `App`, and on the accessibility tree and the scene, which an outset
//! must leave as they are.

use std::cell::RefCell;
use std::rc::Rc;

use super::scale::app_with;
use super::{FRAME_NS, Log, entries};
use crate::test_support::{painter, placed};
use crate::testing;
use crate::{
    App, Axis, AxisScroll, BuildCx, Edges, ElementId, PointerEvent, PointerPhase, Rgba, Role,
    ScrollInput, ScrollInputPhase, Semantics, ShadowStyle, Signal, Transform, Visual, signal,
};

const FILL: Rgba = Rgba(200, 120, 40, 255);
const PAGE: Rgba = Rgba(30, 40, 50, 255);

/// `Edges` with `dp` on every side.
fn all(dp: f32) -> Edges {
    Edges::all(dp)
}

/// A painted box at (`x`, `y`) dp, `w` by `h` dp, whose tap logs `name`.
fn tappable(
    cx: &mut BuildCx,
    (x, y, w, h): (f32, f32, f32, f32),
    name: &'static str,
    log: &Log,
) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || placed(x, y, w, h));
    cx.bind_visual(e, || Visual::default().background(FILL));
    let log = Rc::clone(log);
    cx.on_tap(e, move || log.borrow_mut().push(name.to_owned()));
    e
}

/// A 400 by 400 dp window, drawn once, whose root has no handler and holds what `build`
/// returns. The log is what the tapped elements wrote.
fn window(build: impl FnOnce(&mut BuildCx, &Log) -> Vec<ElementId> + 'static) -> (App, Log) {
    window_with(false, build)
}

/// [`window`] whose root passes input through when `root_passes`, so no own box may be under a
/// point that nothing else covers.
fn window_with(
    root_passes: bool,
    build: impl FnOnce(&mut BuildCx, &Log) -> Vec<ElementId> + 'static,
) -> (App, Log) {
    let log = Log::default();
    let given = Rc::clone(&log);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || placed(0.0, 0.0, 400.0, 400.0));
            cx.bind_visual(root, || Visual::default().background(PAGE));
            cx.set_pass_through(root, root_passes);
            let children = build(cx, &given);
            cx.set_children(root, &children);
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    assert!(app.frame(FRAME_NS).is_some(), "the first frame");
    (app, log)
}

/// Taps at (`x`, `y`) dp and returns what the taps logged since the last call.
fn tap(app: &mut App, log: &Log, x: f32, y: f32) -> Vec<String> {
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, 0));
    let seen = entries(log);
    log.borrow_mut().clear();
    seen
}

/// One 100 by 50 dp element "box" at (100, 100) with `outset`.
fn lone_box(outset: Edges) -> (App, Log) {
    window(move |cx, log| {
        let e = tappable(cx, (100.0, 100.0, 100.0, 50.0), "box", log);
        cx.set_hit_outset(e, outset);
        vec![e]
    })
}

#[test]
fn a_tap_in_the_outset_reaches_the_element() {
    let (mut app, log) = lone_box(Edges {
        top: 10.0,
        end: 20.0,
        bottom: 5.0,
        start: 15.0,
    });
    // The box is x 100..200, y 100..150; each side reaches as far as its own number.
    for (x, y) in [(150.0, 91.0), (219.0, 125.0), (150.0, 154.0), (86.0, 125.0)] {
        assert_eq!(tap(&mut app, &log, x, y), ["box"], "at ({x}, {y})");
    }
    for (x, y) in [(150.0, 89.0), (221.0, 125.0), (150.0, 156.0), (84.0, 125.0)] {
        assert!(tap(&mut app, &log, x, y).is_empty(), "at ({x}, {y})");
    }
}

#[test]
fn no_outset_keeps_the_drawn_hit_area() {
    let (mut app, log) = lone_box(Edges::ZERO);
    assert_eq!(tap(&mut app, &log, 100.0, 100.0), ["box"]);
    assert!(tap(&mut app, &log, 99.0, 125.0).is_empty());
    let (mut app, log) =
        window(|cx, log| vec![tappable(cx, (100.0, 100.0, 100.0, 50.0), "box", log)]);
    assert!(tap(&mut app, &log, 99.0, 125.0).is_empty());
}

/// Two boxes 10 dp apart on one row (x 0..100 and x 110..210). Only the left one has an outset,
/// 20 dp, so it runs into the right one's box. Painted left first or right first.
fn neighbours(left_first: bool) -> (App, Log) {
    window(move |cx, log| {
        let left = tappable(cx, (0.0, 100.0, 100.0, 50.0), "left", log);
        let right = tappable(cx, (110.0, 100.0, 100.0, 50.0), "right", log);
        cx.set_hit_outset(left, all(20.0));
        if left_first {
            vec![left, right]
        } else {
            vec![right, left]
        }
    })
}

#[test]
fn a_neighbours_own_box_beats_an_outset() {
    for left_first in [true, false] {
        let (mut app, log) = neighbours(left_first);
        assert_eq!(tap(&mut app, &log, 105.0, 125.0), ["left"], "the gap");
        assert_eq!(
            tap(&mut app, &log, 115.0, 125.0),
            ["right"],
            "the left outset covers it; the right box is there (left first: {left_first})"
        );
    }
}

/// A card that taps, holding nothing, and a button 20 dp inside it with a 20 dp outset; the
/// card is the button's parent when `inside` is true and an unrelated sibling painted before it
/// otherwise.
fn card_and_button(inside: bool) -> (App, Log) {
    window(move |cx, log| {
        let card = tappable(cx, (50.0, 50.0, 300.0, 300.0), "card", log);
        // A child is placed in its parent's space: (70, 100) on the page either way.
        let at = if inside { (20.0, 50.0) } else { (70.0, 100.0) };
        let button = tappable(cx, (at.0, at.1, 100.0, 50.0), "button", log);
        cx.set_hit_outset(button, all(20.0));
        if inside {
            cx.set_children(card, &[button]);
            vec![card]
        } else {
            vec![card, button]
        }
    })
}

#[test]
fn an_outset_beats_the_container_it_sits_in() {
    let (mut app, log) = card_and_button(true);
    assert_eq!(
        tap(&mut app, &log, 60.0, 125.0),
        ["button"],
        "in the outset"
    );
    assert_eq!(tap(&mut app, &log, 40.0, 125.0), Vec::<String>::new());
    assert_eq!(tap(&mut app, &log, 200.0, 300.0), ["card"], "outside it");
}

#[test]
fn an_outset_loses_to_an_unrelated_box() {
    let (mut app, log) = card_and_button(false);
    assert_eq!(tap(&mut app, &log, 60.0, 125.0), ["card"]);
}

#[test]
fn an_outset_wins_where_no_own_box_is_under() {
    let (mut app, log) = window_with(true, |cx, log| {
        let button = tappable(cx, (100.0, 100.0, 100.0, 50.0), "button", log);
        cx.set_hit_outset(button, all(20.0));
        vec![button]
    });
    assert_eq!(tap(&mut app, &log, 90.0, 125.0), ["button"]);
    assert!(tap(&mut app, &log, 70.0, 125.0).is_empty());
}

/// Two boxes 20 dp apart on one row (x 0..100 and x 120..220), each with a 15 dp outset, so the
/// outsets overlap from x 105 to 115. Painted left first or right first.
fn two_outsets(left_first: bool) -> (App, Log) {
    window(move |cx, log| {
        let left = tappable(cx, (0.0, 100.0, 100.0, 50.0), "left", log);
        let right = tappable(cx, (120.0, 100.0, 100.0, 50.0), "right", log);
        cx.set_hit_outset(left, all(15.0));
        cx.set_hit_outset(right, all(15.0));
        if left_first {
            vec![left, right]
        } else {
            vec![right, left]
        }
    })
}

#[test]
fn the_nearer_of_two_outsets_wins() {
    for left_first in [true, false] {
        let (mut app, log) = two_outsets(left_first);
        assert_eq!(tap(&mut app, &log, 108.0, 125.0), ["left"], "{left_first}");
        assert_eq!(tap(&mut app, &log, 112.0, 125.0), ["right"], "{left_first}");
    }
}

#[test]
fn an_outset_tie_goes_to_the_later_painted() {
    let (mut app, log) = two_outsets(true);
    assert_eq!(tap(&mut app, &log, 110.0, 125.0), ["right"]);
    let (mut app, log) = two_outsets(false);
    assert_eq!(tap(&mut app, &log, 110.0, 125.0), ["left"]);
}

#[test]
fn an_overlay_painted_later_covers_an_outset() {
    let (mut app, log) = window(|cx, log| {
        let button = tappable(cx, (100.0, 100.0, 100.0, 50.0), "button", log);
        cx.set_hit_outset(button, all(20.0));
        let overlay = tappable(cx, (0.0, 0.0, 400.0, 110.0), "overlay", log);
        vec![button, overlay]
    });
    assert_eq!(tap(&mut app, &log, 150.0, 105.0), ["overlay"]);
    assert_eq!(tap(&mut app, &log, 150.0, 130.0), ["button"]);
    assert_eq!(
        tap(&mut app, &log, 150.0, 165.0),
        ["button"],
        "below the overlay"
    );
}

#[test]
fn a_pass_through_box_never_blocks_outsets() {
    let (mut app, log) = window(|cx, log| {
        let button = tappable(cx, (100.0, 100.0, 100.0, 50.0), "button", log);
        cx.set_hit_outset(button, all(20.0));
        let overlay = tappable(cx, (0.0, 0.0, 400.0, 400.0), "overlay", log);
        cx.set_pass_through(overlay, true);
        vec![button, overlay]
    });
    assert_eq!(tap(&mut app, &log, 90.0, 125.0), ["button"]);
}

#[test]
fn a_pass_through_element_has_no_outset() {
    let (mut app, log) = window(|cx, log| {
        let button = tappable(cx, (100.0, 100.0, 100.0, 50.0), "button", log);
        cx.set_hit_outset(button, all(20.0));
        cx.set_pass_through(button, true);
        // A second outset that reaches the same point, from farther away.
        let other = tappable(cx, (0.0, 100.0, 60.0, 50.0), "other", log);
        cx.set_hit_outset(other, all(40.0));
        vec![button, other]
    });
    // 15 dp from the pass-through box and 25 from the other box: the other one is the hit.
    assert_eq!(tap(&mut app, &log, 85.0, 125.0), ["other"]);
    assert!(
        tap(&mut app, &log, 150.0, 95.0).is_empty(),
        "alone, it has none"
    );
}

#[test]
fn an_outset_stops_at_a_clipping_ancestor() {
    let (mut app, log) = window(|cx, log| {
        let clip = cx.element();
        cx.bind_layout(clip, || placed(0.0, 0.0, 200.0, 200.0));
        cx.bind_visual(clip, || Visual::default().background(PAGE).clip(true));
        let button = tappable(cx, (150.0, 150.0, 40.0, 40.0), "button", log);
        cx.set_hit_outset(button, all(30.0));
        cx.set_children(clip, &[button]);
        vec![clip]
    });
    assert_eq!(
        tap(&mut app, &log, 199.0, 170.0),
        ["button"],
        "inside the clip"
    );
    assert!(
        tap(&mut app, &log, 205.0, 170.0).is_empty(),
        "past the clip"
    );
    assert!(
        tap(&mut app, &log, 170.0, 205.0).is_empty(),
        "past the clip"
    );
}

#[test]
fn a_wholly_clipped_element_has_no_outset() {
    // Its shadow reaches into the clip, so it is painted, but its box is wholly outside.
    let (mut app, log) = window(|cx, log| {
        let clip = cx.element();
        cx.bind_layout(clip, || placed(0.0, 0.0, 200.0, 200.0));
        cx.bind_visual(clip, || Visual::default().background(PAGE).clip(true));
        let button = tappable(cx, (50.0, 205.0, 50.0, 40.0), "button", log);
        cx.bind_visual(button, || {
            Visual::default().background(FILL).shadow(ShadowStyle::new(
                0.0,
                30.0,
                Rgba(0, 0, 0, 255),
            ))
        });
        cx.set_hit_outset(button, all(30.0));
        cx.set_children(clip, &[button]);
        vec![clip]
    });
    app.repaint_all();
    let scene = testing::instances(&app.frame(2 * FRAME_NS).expect("a frame").scene);
    assert!(!scene.shadows.is_empty(), "the element is painted");
    assert!(tap(&mut app, &log, 70.0, 195.0).is_empty());
}

#[test]
fn an_outset_scales_with_its_elements_zoom() {
    let got: Log = Rc::default();
    let given = Rc::clone(&got);
    let mut app = app_with(1.0, Some(Transform::scale(0.5)), move |cx| {
        let e = tappable(cx, (0.0, 0.0, 100.0, 100.0), "box", &given);
        cx.set_hit_outset(e, all(20.0));
        vec![e]
    });
    app.frame(FRAME_NS).expect("a frame");
    // Laid out at (0, 0, 100, 100) and drawn at (50, 50, 50, 50): the 20 dp outset is 10 drawn.
    assert_eq!(tap(&mut app, &got, 45.0, 75.0), ["box"]);
    assert!(tap(&mut app, &got, 35.0, 75.0).is_empty());
}

/// `Edges` with 20 dp on every side but side `which` (0 top, 1 end, 2 bottom, 3 start), which
/// is `bad`.
fn one_side(which: usize, bad: f32) -> Edges {
    let mut sides = [20.0; 4];
    sides[which] = bad;
    Edges {
        top: sides[0],
        end: sides[1],
        bottom: sides[2],
        start: sides[3],
    }
}

#[test]
fn a_bad_side_counts_as_zero_alone() {
    // The box is x 100..200, y 100..150; a tap 5 dp past a side is in that side's outset.
    let past = [(150.0, 95.0), (205.0, 125.0), (150.0, 155.0), (95.0, 125.0)];
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -40.0] {
        for which in 0..4 {
            let (mut app, log) = lone_box(one_side(which, bad));
            for (side, (x, y)) in past.into_iter().enumerate() {
                let hit = tap(&mut app, &log, x, y);
                if side == which {
                    assert!(hit.is_empty(), "{bad} on side {which} reaches nothing");
                } else {
                    assert_eq!(hit, ["box"], "{bad} on side {which}, tap at side {side}");
                }
            }
        }
    }
}

#[test]
fn a_huge_outset_is_clamped_and_reaches_far() {
    let got: Log = Rc::default();
    let given = Rc::clone(&got);
    // At zoom 2 an unclamped f32::MAX side is infinite, which reaches nothing.
    let mut app = app_with(1.0, Some(Transform::scale(2.0)), move |cx| {
        let e = tappable(cx, (0.0, 0.0, 100.0, 100.0), "box", &given);
        cx.set_hit_outset(e, all(f32::MAX));
        vec![e]
    });
    app.frame(FRAME_NS).expect("a frame");
    assert_eq!(tap(&mut app, &got, 250.0, 250.0), ["box"]);
}

#[test]
fn a_bound_outset_follows_its_signal() {
    let made: Rc<RefCell<Option<Signal<f32>>>> = Rc::default();
    let out = Rc::clone(&made);
    let (mut app, log) = window(move |cx, log| {
        let dp = signal(0.0_f32);
        *out.borrow_mut() = Some(dp);
        let e = tappable(cx, (100.0, 100.0, 100.0, 50.0), "box", log);
        cx.bind_hit_outset(e, move || Edges::all(dp.get()));
        vec![e]
    });
    let dp = made.borrow().expect("the window built it");
    assert!(tap(&mut app, &log, 90.0, 125.0).is_empty());

    let passes = app.layout_passes();
    app.update(|| dp.set(20.0));
    assert!(app.frame(2 * FRAME_NS).is_some(), "a change repaints");
    assert_eq!(app.layout_passes(), passes, "and lays nothing out again");
    assert_eq!(tap(&mut app, &log, 90.0, 125.0), ["box"]);

    app.update(|| dp.set(0.0));
    assert!(app.frame(3 * FRAME_NS).is_some());
    // -3 is clamped to 0, the stored value: nothing changed, so nothing repaints.
    app.update(|| dp.set(-3.0));
    assert!(app.frame(4 * FRAME_NS).is_none(), "no change, no repaint");
    assert!(tap(&mut app, &log, 90.0, 125.0).is_empty());
}

#[test]
fn hover_over_the_outset_enters_the_element() {
    let log = Log::default();
    let given = Rc::clone(&log);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || placed(0.0, 0.0, 400.0, 400.0));
            let e = tappable(cx, (100.0, 100.0, 100.0, 50.0), "box", &given);
            cx.set_hit_outset(e, all(20.0));
            let seen = Rc::clone(&given);
            cx.on_hover_change(e, move |inside| {
                seen.borrow_mut()
                    .push(if inside { "in" } else { "out" }.to_owned());
            });
            cx.set_children(root, &[e]);
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    assert!(app.frame(FRAME_NS).is_some());
    let t = 2 * FRAME_NS;
    app.hover(90.0, 125.0, t);
    app.hover(70.0, 125.0, t);
    assert_eq!(entries(&log), ["in", "out"]);
}

#[test]
fn a_tap_handler_gets_a_point_outside() {
    let got: Rc<RefCell<Vec<(f32, f32)>>> = Rc::default();
    let given = Rc::clone(&got);
    let (mut app, log) = window(move |cx, log| {
        let e = tappable(cx, (100.0, 100.0, 100.0, 50.0), "box", log);
        cx.set_hit_outset(e, all(20.0));
        cx.on_tap_at(e, move |x, y| given.borrow_mut().push((x, y)));
        vec![e]
    });
    tap(&mut app, &log, 90.0, 125.0);
    assert_eq!(*got.borrow(), [(-10.0, 25.0)]);
}

/// A button with label "Target" at (100, 100), 100 by 50 dp, with `outset`, as the drawn tree
/// and the accessibility tree see it.
fn labelled(outset: Edges) -> App {
    window(move |cx, log| {
        let e = tappable(cx, (100.0, 100.0, 100.0, 50.0), "box", log);
        cx.set_hit_outset(e, outset);
        cx.bind_semantics(e, || Semantics {
            role: Role::Button,
            label: Some("Target".to_owned()),
            ..Semantics::default()
        });
        vec![e]
    })
    .0
}

#[test]
fn the_accessibility_bounds_stay_the_drawn_box() {
    let bounds = |mut app: App| {
        let tree = app.accessibility_tree();
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Target"))
            .expect("in the tree");
        node.bounds().expect("a button has bounds")
    };
    let plain = bounds(labelled(Edges::ZERO));
    let grown = bounds(labelled(all(20.0)));
    assert_eq!(grown, plain, "the outset moves no bound");
    assert_eq!(
        (plain.x0, plain.y0, plain.x1, plain.y1),
        (100.0, 100.0, 200.0, 150.0)
    );
}

#[test]
fn an_outset_draws_nothing() {
    let drawn = |outset| {
        let mut app = labelled(outset);
        app.repaint_all();
        testing::instances(&app.frame(2 * FRAME_NS).expect("a frame").scene)
    };
    let plain = drawn(Edges::ZERO);
    let grown = drawn(all(20.0));
    assert_eq!(format!("{:?}", grown.quads), format!("{:?}", plain.quads));
    assert!(!plain.quads.is_empty());
    assert_eq!(
        format!("{:?}", grown.shadows),
        format!("{:?}", plain.shadows)
    );
    assert_eq!(format!("{:?}", grown.lines), format!("{:?}", plain.lines));
}

#[test]
fn a_nearer_outset_of_a_nested_child_wins() {
    // The child's outset lies inside its parent's outset; the nearer box wins in the overlap.
    let (mut app, log) = window(|cx, log| {
        let parent = tappable(cx, (50.0, 50.0, 200.0, 200.0), "parent", log);
        let child = tappable(cx, (20.0, 20.0, 50.0, 50.0), "child", log);
        cx.set_hit_outset(parent, all(30.0));
        cx.set_hit_outset(child, all(40.0));
        cx.set_children(parent, &[child]);
        vec![parent]
    });
    assert_eq!(
        tap(&mut app, &log, 35.0, 95.0),
        ["parent"],
        "parent is nearer"
    );
    assert_eq!(
        tap(&mut app, &log, 55.0, 95.0),
        ["child"],
        "over the parent's box"
    );
}

#[test]
fn a_floating_outset_loses_to_boxes_under_it() {
    let (mut app, log) = window(|cx, log| {
        let row = tappable(cx, (0.0, 200.0, 400.0, 100.0), "row", log);
        let button = tappable(cx, (150.0, 170.0, 100.0, 40.0), "button", log);
        cx.set_hit_outset(button, all(20.0));
        cx.set_on_top(button, true);
        vec![row, button]
    });
    assert_eq!(
        tap(&mut app, &log, 140.0, 215.0),
        ["row"],
        "over the row's box"
    );
    assert_eq!(
        tap(&mut app, &log, 140.0, 185.0),
        ["button"],
        "over the page"
    );
}

#[test]
fn a_wheel_in_the_outset_reaches_the_element() {
    let (mut app, log) = window(|cx, log| {
        let e = tappable(cx, (100.0, 100.0, 100.0, 50.0), "box", log);
        cx.set_hit_outset(e, all(20.0));
        let seen = Rc::clone(log);
        cx.on_scroll_input(e, Axis::Vertical, move |input| {
            if matches!(input, AxisScroll::Step { .. }) {
                seen.borrow_mut().push("scrolled".to_owned());
            }
            true
        });
        vec![e]
    });
    let at = |x| ScrollInput::new(x, 125.0, 0.0, -10.0, 2 * FRAME_NS, ScrollInputPhase::Step);
    app.scroll_input(at(90.0));
    assert_eq!(entries(&log), ["scrolled"]);
    app.scroll_input(at(70.0));
    assert_eq!(
        entries(&log),
        ["scrolled"],
        "past the outset nothing hears it"
    );
}
