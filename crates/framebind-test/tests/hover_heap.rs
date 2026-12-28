//! A pointer move that enters and leaves nothing allocates nothing. Entering and leaving cost what
//! a signal write that reruns a binding costs.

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

/// One dp is one px here.
const SCALE: f32 = 1.0;

/// The new value takes the old one's box, and the runtime keeps the room of its lists.
const BINDING_WRITE_OPS: u64 = 0;

/// Entering or leaving a box whose hover handler writes no signal.
const QUIET_HOVER_OPS: u64 = 0;

/// The box that repaints, the one whose handler writes nothing, and the one without a handler, in
/// dp.
const LIT_BOX: (f32, f32) = (20.0, 20.0);
const QUIET_BOX: (f32, f32) = (220.0, 20.0);
const BARE_BOX: (f32, f32) = (20.0, 220.0);

/// A box 100 dp square at `(x, y)` dp.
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

/// The app and a control flag, whose write is the yardstick.
struct Window {
    app: TestApp,
    control: Signal<bool>,
}

/// Three squares: the first lights up while hovered, the second has a hover handler that does
/// nothing, and the third has none. A fourth follows the control flag.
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
    fn hover(&mut self, (x, y): (f32, f32)) -> bool {
        let at = self.app.now_ns();
        self.app.app_mut().hover(x * SCALE, y * SCALE, at)
    }

    /// The window at rest after both handlers were entered and left. The pointer is on the bare
    /// square.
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
    // A repaint under a still pointer looks again for what is hovered and finds the same element.
    let control = w.control;
    w.app.update(|| control.set(true));
    let (drew, ops) = count(|| w.app.frame());
    assert!(drew, "the control's write repaints");
    assert_eq!(ops, 0, "the look under the pointer");
    w.app.assert_steady();
}
