//! The heap operations of hover (rule 11): a pointer move inside one element, or over nothing
//! that is hovered, makes none; entering and leaving cost what any signal write that reruns a
//! binding costs, and the frames around them make none. The counting allocator is this binary's
//! global allocator, so it is its own test binary. `framebind-core` forbids `unsafe` and cannot
//! count, so these tests live here.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Cursor, Dimension, ElementId, LayoutStyle, Offsets, Position, Rgba, Signal, Visual,
    signal,
};
use framebind_test::heap::{self, CountingAllocator, count};
use framebind_test::{TestApp, TestAppConfig};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const IDLE: Rgba = Rgba(240, 240, 240, 255);
const LIT: Rgba = Rgba(30, 30, 30, 255);

/// One dp is one px in this window, so a position in dp is the same number in px.
const SCALE: f32 = 1.0;

/// The heap operations of a signal write that reruns one binding: none. The new value takes the
/// old one's place in its box (`Signal::set`), and the write's walk and the binding's rerun
/// touch no heap, as the runtime keeps its lists' room (`reactive_heap.rs`,
/// `docs/architecture.md` §8; 10 before 2026-12-17, then 2, the box, before 2026-12-18).
const BINDING_WRITE_OPS: u64 = 0;

/// The heap operations of a hover handler that writes no signal, entering or leaving: none, the
/// handler's call scope included.
const QUIET_HOVER_OPS: u64 = 0;

/// Where the elements are, in dp: the box that repaints, the box with a handler that writes
/// nothing, and the box with no handler at all.
const LIT_BOX: (f32, f32) = (20.0, 20.0);
const QUIET_BOX: (f32, f32) = (220.0, 20.0);
const BARE_BOX: (f32, f32) = (20.0, 220.0);

/// A box 100 dp square at `(x, y)` dp, filled with `fill`'s current value.
fn square(cx: &mut BuildCx, (x, y): (f32, f32), fill: impl Fn() -> Rgba + 'static) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        width: Dimension::Dp(100.0),
        height: Dimension::Dp(100.0),
        ..LayoutStyle::default()
    });
    cx.bind_visual(e, move || Visual::default().background(fill()));
    e
}

/// What the tests drive: the app and the control flag, whose write is the yardstick.
struct Window {
    app: TestApp,
    control: Signal<bool>,
}

/// Three squares in a 400 dp window, drawn and at rest: the first lights while hovered, the
/// second has a hover handler that writes nothing, the third has none. A fourth square follows
/// the control flag, which a plain write changes, to count a signal write's own cost.
fn window() -> Window {
    let made: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let out = Rc::clone(&made);
    let config = TestAppConfig {
        width_px: 400,
        height_px: 400,
        scale: SCALE,
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        let (lit, control) = (signal(false), signal(false));
        out.set(Some(control));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let hovered = square(cx, LIT_BOX, move || if lit.get() { LIT } else { IDLE });
            cx.on_hover_change(hovered, move |inside| lit.set(inside));
            cx.set_cursor(hovered, Cursor::Pointer);
            let quiet = square(cx, QUIET_BOX, || IDLE);
            cx.on_hover_change(quiet, |_| {});
            let bare = square(cx, BARE_BOX, || IDLE);
            let followed = square(
                cx,
                (220.0, 220.0),
                move || {
                    if control.get() { LIT } else { IDLE }
                },
            );
            cx.set_children(root, &[hovered, quiet, bare, followed]);
            root
        }
    });
    assert!(heap::is_installed(), "the counting allocator counts");
    let control = made.take().expect("built");
    Window { app, control }
}

impl Window {
    /// Hovers at `(x, y)` dp, at the time the harness's clock shows now.
    fn hover(&mut self, (x, y): (f32, f32)) -> bool {
        let at = self.app.now_ns();
        self.app.app_mut().hover(x * SCALE, y * SCALE, at)
    }

    /// The window after the first hover has set up what a hover uses, at rest, the pointer on
    /// the bare square: both handlers have been entered and left once.
    fn warmed() -> Window {
        let mut w = window();
        for at in [LIT_BOX, QUIET_BOX, BARE_BOX, LIT_BOX, BARE_BOX] {
            w.hover(inside(at, 10.0));
            w.app.settle();
        }
        for value in [true, false] {
            let control = w.control;
            w.app.update(|| control.set(value));
            w.app.settle();
        }
        w
    }
}

/// A point `offset` dp inside the box at `origin`.
fn inside(origin: (f32, f32), offset: f32) -> (f32, f32) {
    (origin.0 + offset, origin.1 + offset)
}

#[test]
fn hover_move_allocates_nothing() {
    let mut w = Window::warmed();
    w.hover(inside(LIT_BOX, 10.0));
    w.app.settle();
    for (name, origin) in [("a hovered box", LIT_BOX), ("a quiet box", QUIET_BOX)] {
        w.hover(inside(origin, 5.0));
        w.app.settle();
        for step in 0..20u8 {
            let to = inside(origin, 5.0 + f32::from(step) * 4.0);
            let (wanted, ops) = count(|| w.hover(to));
            assert_eq!(ops, 0, "{name}, move {step}");
            assert!(!wanted, "{name}, move {step} wants no frame");
        }
    }
}

#[test]
fn hover_over_nothing_hovered_allocates_nothing() {
    let mut w = Window::warmed();
    for step in 0..20u8 {
        let to = inside(BARE_BOX, 5.0 + f32::from(step) * 4.0);
        let (wanted, ops) = count(|| w.hover(to));
        assert_eq!(ops, 0, "move {step}");
        assert!(!wanted, "move {step} wants no frame");
    }
    w.app.assert_at_rest();
}

#[test]
fn entering_and_leaving_cost_one_binding_write() {
    let mut w = Window::warmed();
    let control = w.control;
    let ((), written) = count(|| w.app.update(|| control.set(true)));
    assert_eq!(written, BINDING_WRITE_OPS, "the control write");
    w.app.settle();
    let (_, entered) = count(|| w.hover(inside(LIT_BOX, 10.0)));
    assert_eq!(entered, written, "entering a box that repaints");
    w.app.settle();
    let (_, left) = count(|| w.hover(inside(BARE_BOX, 10.0)));
    assert_eq!(left, written, "leaving it");
}

#[test]
fn a_quiet_handler_allocates_nothing() {
    let mut w = Window::warmed();
    let (_, entered) = count(|| w.hover(inside(QUIET_BOX, 10.0)));
    assert_eq!(entered, QUIET_HOVER_OPS, "entering");
    let (_, left) = count(|| w.hover(inside(BARE_BOX, 10.0)));
    assert_eq!(left, QUIET_HOVER_OPS, "leaving");
}

#[test]
fn frames_after_a_hover_are_steady() {
    let mut w = Window::warmed();
    w.hover(inside(LIT_BOX, 10.0));
    assert!(w.app.frame(), "the entry repaints");
    w.app.assert_steady();
    w.hover(inside(BARE_BOX, 10.0));
    assert!(w.app.frame(), "the exit repaints");
    w.app.assert_steady();
}

#[test]
fn hover_end_costs_what_leaving_does() {
    let mut w = Window::warmed();
    w.hover(inside(LIT_BOX, 10.0));
    w.app.settle();
    let (_, ops) = count(|| w.app.app_mut().hover_end());
    assert_eq!(
        ops, BINDING_WRITE_OPS,
        "hover_end out of a box that repaints"
    );
    w.app.settle();
    let (_, none) = count(|| w.app.app_mut().hover_end());
    assert_eq!(none, 0, "hover_end with nothing hovered");
}

#[test]
fn cursor_allocates_nothing() {
    let mut w = Window::warmed();
    w.hover(inside(LIT_BOX, 10.0));
    w.app.settle();
    let (cursor, ops) = count(|| w.app.app().cursor());
    assert_eq!((cursor, ops), (Cursor::Pointer, 0), "over a box that asks");
    w.hover(inside(BARE_BOX, 10.0));
    w.app.settle();
    let (cursor, ops) = count(|| w.app.app().cursor());
    assert_eq!(
        (cursor, ops),
        (Cursor::Default, 0),
        "over one that does not"
    );
}

#[test]
fn looking_again_under_a_still_pointer_allocates_nothing() {
    let mut w = Window::warmed();
    w.hover(inside(QUIET_BOX, 10.0));
    w.app.settle();
    // A repaint under a pointer that has not moved: the frame looks again for what is hovered,
    // finds the same element and calls nothing.
    let control = w.control;
    w.app.update(|| control.set(true));
    let (drew, ops) = count(|| w.app.frame());
    assert!(drew, "the control's write repaints");
    assert_eq!(ops, 0, "the look under the pointer");
    w.app.assert_steady();
}
