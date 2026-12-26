//! Hover and the cursor: what the host's pointer position that is not pressed does to an
//! element's hover handler and to `App::cursor`, checked through `App` and its handlers.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use crate::test_support::{painter, placed};
use crate::tests::{FRAME_NS, Log, entries};
use crate::{
    App, Axis, AxisScroll, BuildCx, Cursor, ElementId, PointerEvent, PointerKind, PointerPhase,
    Rgba, ScrollInput, ScrollInputPhase, Signal, Transform, Visual, signal,
};

const FILL: Rgba = Rgba(200, 120, 40, 255);
const LIT: Rgba = Rgba(40, 120, 200, 255);

/// A time the app trusts: just after its first frame.
const T: i64 = 2 * FRAME_NS;

/// A painted box at (`x`, `y`) dp below its parent, `w` by `h` dp.
fn filled_box(cx: &mut BuildCx, (x, y, w, h): (f32, f32, f32, f32)) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || placed(x, y, w, h));
    cx.bind_visual(e, || Visual::default().background(FILL));
    e
}

/// `e` writes "`name` in" and "`name` out" to the log as the pointer enters and leaves it.
fn watch(cx: &mut BuildCx, e: ElementId, log: &Log, name: &'static str) {
    let log = Rc::clone(log);
    cx.on_hover_change(e, move |inside| {
        let what = if inside { "in" } else { "out" };
        log.borrow_mut().push(format!("{name} {what}"));
    });
}

/// A 400 by 400 dp window at `scale` px per dp, whose root (no handler) holds what `build`
/// returns, drawn once. The log is what the watched elements wrote.
fn window_at(
    scale: f32,
    build: impl FnOnce(&mut BuildCx, &Log) -> Vec<ElementId> + 'static,
) -> (App, Log) {
    let log = Log::default();
    let given = Rc::clone(&log);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = filled_box(cx, (0.0, 0.0, 400.0, 400.0));
            let children = build(cx, &given);
            cx.set_children(root, &children);
            root
        }
    });
    let side = (400.0 * scale) as u32;
    app.set_viewport(side, side, scale);
    assert!(app.frame(FRAME_NS).is_some(), "the first frame");
    (app, log)
}

fn window(build: impl FnOnce(&mut BuildCx, &Log) -> Vec<ElementId> + 'static) -> (App, Log) {
    window_at(1.0, build)
}

/// Two watched boxes: `a` at (0, 0) and `b` at (200, 0), each 100 dp square.
fn two_boxes() -> (App, Log) {
    window(|cx, log| {
        let a = filled_box(cx, (0.0, 0.0, 100.0, 100.0));
        let b = filled_box(cx, (200.0, 0.0, 100.0, 100.0));
        watch(cx, a, log, "a");
        watch(cx, b, log, "b");
        vec![a, b]
    })
}

#[test]
fn hover_enters_and_exits_once() {
    let (mut app, log) = two_boxes();
    app.hover(50.0, 50.0, T);
    app.hover(60.0, 70.0, T);
    app.hover(10.0, 10.0, T);
    assert_eq!(
        entries(&log),
        ["a in"],
        "moves inside one element call nothing"
    );
    app.hover(250.0, 50.0, T);
    assert_eq!(entries(&log), ["a in", "a out", "b in"], "out before in");
    app.hover(350.0, 350.0, T);
    assert_eq!(
        entries(&log),
        ["a in", "a out", "b in", "b out"],
        "the root has none"
    );
    app.hover(260.0, 50.0, T);
    app.hover_end();
    app.hover_end();
    let seen = entries(&log);
    assert_eq!(
        &seen[4..],
        ["b in", "b out"],
        "hover_end leaves once, then does nothing"
    );
}

#[test]
fn nested_hover_targets_choose_the_nearest() {
    let (mut app, log) = window(|cx, log| {
        let outer = filled_box(cx, (0.0, 0.0, 200.0, 200.0));
        let inner = filled_box(cx, (50.0, 50.0, 100.0, 100.0));
        let quiet = filled_box(cx, (10.0, 10.0, 20.0, 20.0));
        watch(cx, outer, log, "outer");
        watch(cx, inner, log, "inner");
        cx.set_children(outer, &[inner, quiet]);
        vec![outer]
    });
    app.hover(5.0, 5.0, T);
    app.hover(75.0, 75.0, T);
    app.hover(5.0, 5.0, T);
    // `quiet` has no handler: the pointer over it stays on the outer element.
    app.hover(15.0, 15.0, T);
    assert_eq!(
        entries(&log),
        ["outer in", "outer out", "inner in", "inner out", "outer in"]
    );
}

/// An element that taps, presses, pans and swallows touches, inside a scroller, and a second
/// element that holds the focus.
struct Pressable {
    focus: Signal<Option<ElementId>>,
    other: ElementId,
    press: Signal<Option<ElementId>>,
}

fn pressable_window() -> (App, Log, Pressable) {
    let seen: Rc<Cell<Option<(ElementId, Pressable)>>> = Rc::default();
    let out = Rc::clone(&seen);
    let (app, log) = window(move |cx, log| {
        let scroller = filled_box(cx, (0.0, 0.0, 300.0, 300.0));
        cx.set_scrollable(scroller, true);
        let target = filled_box(cx, (0.0, 0.0, 100.0, 100.0));
        let other = filled_box(cx, (150.0, 0.0, 100.0, 100.0));
        for (name, hook) in [("tap", 0), ("press", 1), ("down", 2), ("pan", 3)] {
            let log = Rc::clone(log);
            match hook {
                0 => cx.on_tap(target, move || log.borrow_mut().push(name.to_owned())),
                1 => cx.on_press_change(target, move |_| log.borrow_mut().push(name.to_owned())),
                2 => cx.on_down(target, move || {
                    log.borrow_mut().push(name.to_owned());
                    false
                }),
                _ => cx.on_pan(target, crate::Axis::Both, move |_| {
                    log.borrow_mut().push(name.to_owned());
                }),
            }
        }
        watch(cx, target, log, "target");
        cx.set_children(scroller, &[target, other]);
        let env = cx.env();
        out.set(Some((
            other,
            Pressable {
                focus: env.focus,
                other,
                press: env.press,
            },
        )));
        vec![scroller]
    });
    let (_, kept) = seen.take().expect("built");
    (app, log, kept)
}

#[test]
fn hover_never_taps_or_presses() {
    let (mut app, log, p) = pressable_window();
    app.update(|| p.focus.set(Some(p.other)));
    app.key_mode.set(true);
    app.hover(50.0, 50.0, T);
    app.hover(60.0, 60.0, T + FRAME_NS);
    app.hover_end();
    assert_eq!(
        entries(&log),
        ["target in", "target out"],
        "only the hover handler ran"
    );
    assert_eq!(
        app.update(|| p.press.get_untracked()),
        None,
        "nothing is pressed"
    );
    assert_eq!(
        app.update(|| p.focus.get_untracked()),
        Some(p.other),
        "the focus stays"
    );
    assert!(!app.gesture_active(), "no gesture began");
    assert!(
        app.next_deadline_ns().is_none(),
        "no press delay is waiting"
    );
    assert!(app.key_mode.get(), "key mode is as it was");
}

#[test]
fn hover_over_nothing_wants_no_frame() {
    let lit: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let given = Rc::clone(&lit);
    let (mut app, _) = window(move |cx, log| {
        let quiet = filled_box(cx, (0.0, 0.0, 100.0, 100.0));
        watch(cx, quiet, log, "quiet");
        let paints = filled_box(cx, (200.0, 0.0, 100.0, 100.0));
        let on = signal(false);
        given.set(Some(on));
        cx.bind_visual(paints, move || {
            Visual::default().background(if on.get() { LIT } else { FILL })
        });
        cx.on_hover_change(paints, move |inside| on.set(inside));
        vec![quiet, paints]
    });
    assert!(!app.hover(350.0, 350.0, T), "over nothing hovered");
    assert!(app.frame(T).is_none(), "and nothing is drawn");
    assert!(!app.hover(50.0, 50.0, T), "a handler that writes no signal");
    assert!(app.frame(T).is_none(), "so nothing is drawn");
    assert!(
        app.hover(250.0, 50.0, T),
        "a handler that repaints wants one"
    );
    assert!(app.frame(T).is_some(), "and gets it");
    assert!(app.frame(T).is_none(), "once");
    assert!(app.hover(350.0, 350.0, T), "leaving repaints too");
}

#[test]
fn removed_element_ends_its_hover() {
    let shown: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let given = Rc::clone(&shown);
    let (mut app, log) = window(move |cx, log| {
        let on = signal(true);
        given.set(Some(on));
        let list = cx.element();
        let log = Rc::clone(log);
        cx.bind_children(list, move |cx| {
            if !on.get() {
                return Vec::new();
            }
            let a = filled_box(cx, (0.0, 0.0, 100.0, 100.0));
            watch(cx, a, &log, "a");
            vec![a]
        });
        vec![list]
    });
    let shown = shown.take().expect("built");
    app.hover(50.0, 50.0, T);
    app.update(|| shown.set(false));
    assert!(app.frame(T).is_some(), "the element is gone");
    app.hover(60.0, 60.0, T);
    app.hover_end();
    assert_eq!(
        entries(&log),
        ["a in"],
        "no call for the element that is gone"
    );
    app.update(|| shown.set(true));
    assert!(app.frame(2 * T).is_some());
    app.hover(50.0, 50.0, 2 * T);
    assert_eq!(
        entries(&log),
        ["a in", "a in"],
        "the new element is entered afresh"
    );
}

#[test]
fn non_finite_hover_is_refused() {
    let (mut app, log) = two_boxes();
    app.hover(50.0, 50.0, T);
    for (x, y) in [
        (f32::NAN, 50.0),
        (50.0, f32::NAN),
        (f32::INFINITY, 50.0),
        (50.0, f32::NEG_INFINITY),
    ] {
        assert!(!app.hover(x, y, T), "({x}, {y})");
    }
    assert_eq!(
        entries(&log),
        ["a in"],
        "a refused position changes nothing"
    );
    app.hover(250.0, 50.0, T);
    assert_eq!(
        entries(&log),
        ["a in", "a out", "b in"],
        "and the hover goes on"
    );
}

#[test]
fn hover_huge_in_dp_is_refused() {
    let (mut app, log) = window_at(0.5, |cx, log| {
        let a = filled_box(cx, (0.0, 0.0, 100.0, 100.0));
        watch(cx, a, log, "a");
        vec![a]
    });
    app.hover(25.0, 25.0, T);
    // Finite in px, but 2 px per dp turned the other way is infinite in dp.
    assert!(!app.hover(f32::MAX, 25.0, T));
    assert_eq!(entries(&log), ["a in"], "the position is refused whole");
}

#[test]
fn hover_outside_the_window_leaves() {
    let (mut app, log) = two_boxes();
    for outside in [(-10.0, -10.0), (500.0, 50.0)] {
        app.hover(50.0, 50.0, T);
        app.hover(outside.0, outside.1, T);
    }
    assert_eq!(entries(&log), ["a in", "a out", "a in", "a out"]);
}

#[test]
fn mouse_press_keeps_the_hovered_element() {
    let (mut app, log) = two_boxes();
    app.hover(50.0, 50.0, T);
    for (phase, x) in [
        (PointerPhase::Down, 250.0),
        (PointerPhase::Move, 260.0),
        (PointerPhase::Up, 260.0),
    ] {
        let press = PointerEvent::touch(phase, 0, x, 50.0, T).with_kind(PointerKind::Mouse);
        app.pointer(press);
    }
    assert_eq!(entries(&log), ["a in"], "the press changed no hover");
    app.frame(2 * T);
    assert_eq!(entries(&log), ["a in"], "nor did the frame after it");
}

/// A scroller over two watched boxes, `a` at the top (it asks for the text beam: `b` does not)
/// and `b` below it, 100 dp square each. One wheel step of -100 dp puts `b` under (50, 50). `a`'s
/// handler panics when the pointer leaves it if `a_panics_on_exit`.
fn scrolling_window(a_panics_on_exit: bool) -> (App, Log) {
    window(move |cx, log| {
        let scroller = filled_box(cx, (0.0, 0.0, 400.0, 400.0));
        let offset = signal(0.0_f32);
        cx.on_scroll_input(scroller, Axis::Vertical, move |input| {
            if let AxisScroll::Step { delta_dp } = input {
                offset.set(offset.get_untracked() + delta_dp);
            }
            true
        });
        let content = cx.element();
        cx.bind_layout(content, || placed(0.0, 0.0, 200.0, 200.0));
        cx.bind_transform(content, move || Transform::translate(0.0, offset.get()));
        let a = filled_box(cx, (0.0, 0.0, 100.0, 100.0));
        let b = filled_box(cx, (0.0, 100.0, 100.0, 100.0));
        if a_panics_on_exit {
            cx.on_hover_change(a, |inside| assert!(inside, "a's exit panics"));
        } else {
            watch(cx, a, log, "a");
        }
        watch(cx, b, log, "b");
        cx.set_cursor(b, Cursor::Text);
        cx.set_children(content, &[a, b]);
        cx.set_children(scroller, &[content]);
        vec![scroller]
    })
}

fn scroll_one_box_up(app: &mut App) {
    let moved = ScrollInput::new(50.0, 50.0, 0.0, -100.0, T, ScrollInputPhase::Step);
    assert!(app.scroll_input(moved), "the scroll wants a frame");
}

#[test]
fn scrolling_under_a_still_pointer_moves_the_hover() {
    let (mut app, log) = scrolling_window(false);
    app.hover(50.0, 50.0, T);
    scroll_one_box_up(&mut app);
    assert_eq!(entries(&log), ["a in"], "nothing is painted yet");
    assert!(app.frame(2 * T).is_some());
    assert_eq!(
        entries(&log),
        ["a in", "a out", "b in"],
        "the frame looked again"
    );
    assert_eq!(app.cursor(), Cursor::Text, "and the cursor follows it");
    assert!(app.frame(3 * T).is_none(), "nothing is wanted at rest");
}

#[test]
fn a_panic_in_the_look_under_the_pointer_repaints() {
    let (mut app, _) = scrolling_window(true);
    app.hover(50.0, 50.0, T);
    scroll_one_box_up(&mut app);
    let drawn = catch_unwind(AssertUnwindSafe(|| app.frame(2 * T)));
    assert!(drawn.is_err(), "the handler's panic leaves the frame");
    assert!(
        app.frame(3 * T).is_some(),
        "the next frame paints what was lost"
    );
}

#[test]
fn a_mouse_drag_keeps_its_hovered_element() {
    let (mut app, log) = scrolling_window(false);
    app.hover(50.0, 50.0, T);
    let mouse = |phase| PointerEvent::touch(phase, 0, 50.0, 50.0, T).with_kind(PointerKind::Mouse);
    app.pointer(mouse(PointerPhase::Down));
    scroll_one_box_up(&mut app);
    assert!(app.frame(2 * T).is_some());
    assert_eq!(
        entries(&log),
        ["a in"],
        "the frame keeps the hover while the button is down"
    );
    app.pointer(mouse(PointerPhase::Up));
    // The host sends hover at the release position, as its contract says.
    app.hover(50.0, 50.0, T);
    assert_eq!(
        entries(&log),
        ["a in", "a out", "b in"],
        "and the hover at the release moves it"
    );
}

#[test]
fn hover_position_is_in_physical_px() {
    let (mut app, log) = window_at(2.0, |cx, log| {
        let a = filled_box(cx, (0.0, 0.0, 100.0, 100.0));
        watch(cx, a, log, "a");
        vec![a]
    });
    app.hover(250.0, 50.0, T);
    assert!(
        entries(&log).is_empty(),
        "250 px is 125 dp, outside the box"
    );
    app.hover(190.0, 190.0, T);
    assert_eq!(entries(&log), ["a in"], "190 px is 95 dp, inside it");
}

/// Boxes for the cursor tests: an outer box asking for the pointer, an inner one with no
/// cursor, a leaf asking for the text beam, and a box that asks for the default over its
/// parent's pointer.
fn cursor_window() -> App {
    let (app, _) = window(|cx, _| {
        let outer = filled_box(cx, (0.0, 0.0, 200.0, 200.0));
        let inner = filled_box(cx, (50.0, 50.0, 100.0, 100.0));
        let leaf = filled_box(cx, (10.0, 10.0, 20.0, 20.0));
        let explicit = filled_box(cx, (150.0, 150.0, 40.0, 40.0));
        cx.set_cursor(outer, Cursor::Pointer);
        cx.set_cursor(leaf, Cursor::Text);
        cx.set_cursor(explicit, Cursor::Default);
        cx.set_children(inner, &[leaf]);
        cx.set_children(outer, &[inner, explicit]);
        vec![outer]
    });
    app
}

#[test]
fn cursor_follows_the_hovered_path() {
    let mut app = cursor_window();
    assert_eq!(app.cursor(), Cursor::Default, "before any hover");
    app.hover(10.0, 10.0, T);
    assert_eq!(app.cursor(), Cursor::Pointer, "the outer box's");
    app.hover(55.0, 55.0, T);
    assert_eq!(app.cursor(), Cursor::Pointer, "the inner box asks for none");
    app.hover(65.0, 65.0, T);
    assert_eq!(app.cursor(), Cursor::Text, "the nearest on the path");
    app.hover(160.0, 160.0, T);
    assert_eq!(
        app.cursor(),
        Cursor::Default,
        "a box may ask for the default"
    );
    app.hover(350.0, 350.0, T);
    assert_eq!(app.cursor(), Cursor::Default, "nothing on the path asks");
}

#[test]
fn hover_end_resets_the_cursor() {
    let mut app = cursor_window();
    app.hover(65.0, 65.0, T);
    assert_eq!(app.cursor(), Cursor::Text);
    app.hover_end();
    assert_eq!(app.cursor(), Cursor::Default);
}

#[test]
fn a_panicking_hover_handler_strands_nothing() {
    let runs = Rc::new(Cell::new(0_u32));
    let counted = Rc::clone(&runs);
    let (mut app, log) = window(move |cx, log| {
        let a = filled_box(cx, (0.0, 0.0, 100.0, 100.0));
        let b = filled_box(cx, (200.0, 0.0, 100.0, 100.0));
        let seen = Rc::clone(log);
        cx.on_hover_change(a, move |inside| {
            assert!(inside, "a's exit panics");
            seen.borrow_mut().push("a in".to_owned());
        });
        // What b's handler writes repaints b: the effect must run before the panic goes on.
        let lit = signal(false);
        cx.bind_visual(b, move || {
            counted.set(counted.get() + 1);
            Visual::default().background(if lit.get() { LIT } else { FILL })
        });
        let seen = Rc::clone(log);
        cx.on_hover_change(b, move |inside| {
            lit.set(inside);
            seen.borrow_mut().push(format!("b {inside}"));
        });
        vec![a, b]
    });
    app.hover(50.0, 50.0, T);
    let before = runs.get();
    let moved = catch_unwind(AssertUnwindSafe(|| app.hover(250.0, 50.0, T)));
    assert!(moved.is_err(), "the panic is raised after the event");
    assert_eq!(entries(&log), ["a in", "b true"], "the entry still ran");
    assert_eq!(runs.get(), before + 1, "and the effect it woke ran first");
    app.hover(50.0, 50.0, T);
    assert_eq!(
        entries(&log),
        ["a in", "b true", "b false", "a in"],
        "the handler that panicked is still there"
    );
}
