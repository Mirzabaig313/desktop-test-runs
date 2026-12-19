//! The heap operations of a right click (rule 11 and guideline 48): its press makes those of one
//! write of `Env::press`, as a touch's write does, and its release makes none, the handler's call
//! included; a handler that writes a signal adds what that write costs. The counting allocator is
//! this binary's global allocator, so it is its own test binary. `framebind-core` forbids
//! `unsafe` and cannot count, so these tests live here.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    Axis, BuildCx, Dimension, ElementId, Env, LayoutStyle, PointerButton, PointerEvent,
    PointerKind, PointerPhase, Rgba, Signal, Visual, signal,
};
use framebind_test::heap::{self, CountingAllocator, count};
use framebind_test::{TestApp, TestAppConfig};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// The heap operations of the write of `Env::press` with nothing that reads it: none, the same as
/// for the write alone (the set reuses the signal's box; 2 before 2026-12-18). The hit path is a kept list and the press is a field of
/// the app, so the press of the button adds none. The box can be tapped and its root can be
/// dragged, so the press has every recognizer to look past.
const PRESS_WRITE_OPS: u64 = 0;

/// The heap operations of a release whose handler writes nothing: its call scope is used again.
const QUIET_RELEASE_OPS: u64 = 0;

/// The heap operations of the handler's signal write in place, which reruns one binding: none,
/// the same as for a write with no click (the runtime keeps its lists' room).
const BINDING_WRITE_OPS: u64 = 0;

/// The side of each square box, in dp: one lies below the other, from the top left corner.
const SIDE_DP: f32 = 100.0;
/// The middles of the box whose handler writes nothing and of the one that repaints.
const QUIET: (f32, f32) = (50.0, 50.0);
const LIT: (f32, f32) = (50.0, 150.0);

/// A square box filled with `fill`'s current value.
fn square(cx: &mut BuildCx, fill: impl Fn() -> Rgba + 'static) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || LayoutStyle {
        width: Dimension::Dp(SIDE_DP),
        height: Dimension::Dp(SIDE_DP),
        ..LayoutStyle::default()
    });
    cx.bind_visual(e, move || Visual::default().background(fill()));
    e
}

/// The shade and the env, made inside the root's build.
type Made = Rc<Cell<Option<(Signal<u8>, Env)>>>;

/// The two boxes in a 400 px window at 1 px per dp, at rest, after each was clicked twice, with
/// the clicks of the first, the shade of the second and the app's env.
fn warmed() -> (TestApp, Rc<Cell<u32>>, Signal<u8>, Env) {
    let clicks = Rc::new(Cell::new(0));
    let counted = Rc::clone(&clicks);
    let made: Made = Rc::default();
    let out = Rc::clone(&made);
    let config = TestAppConfig {
        width_px: 400,
        height_px: 400,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        let shade = signal(0);
        move |cx: &mut BuildCx| {
            out.set(Some((shade, cx.env())));
            let root = cx.element();
            cx.on_pan(root, Axis::Both, |_| {});
            let quiet = square(cx, || Rgba(240, 240, 240, 255));
            cx.on_secondary_click_at(quiet, move |_, _| counted.set(counted.get() + 1));
            cx.on_tap(quiet, || {});
            let lit = square(cx, move || Rgba(shade.get(), 30, 30, 255));
            cx.on_secondary_click_at(lit, move |_, _| shade.update(|s| *s += 1));
            cx.set_children(root, &[quiet, lit]);
            root
        }
    });
    assert!(heap::is_installed(), "the counting allocator counts");
    for at in [QUIET, LIT, QUIET, LIT] {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            button(&mut app, phase, at);
        }
        app.settle();
    }
    let (shade, env) = made.take().expect("built");
    (app, clicks, shade, env)
}

/// The secondary button going down or up at (`x`, `y`) dp.
fn button(app: &mut TestApp, phase: PointerPhase, (x, y): (f32, f32)) -> bool {
    let event = PointerEvent::touch(phase, 0, x, y, app.now_ns())
        .with_kind(PointerKind::Mouse)
        .with_button(PointerButton::Secondary);
    app.app_mut().pointer(event)
}

#[test]
fn a_secondary_click_costs_one_press_write() {
    let (mut app, clicks, _, env) = warmed();
    let ((), written) = count(|| app.update(|| env.press.set(None)));
    assert_eq!(written, PRESS_WRITE_OPS, "the write alone");
    for n in 3..20 {
        let (_, pressed) = count(|| button(&mut app, PointerPhase::Down, QUIET));
        let (_, released) = count(|| button(&mut app, PointerPhase::Up, QUIET));
        assert_eq!((pressed, released), (PRESS_WRITE_OPS, QUIET_RELEASE_OPS));
        assert_eq!(clicks.get(), n, "the handler ran");
    }
    app.assert_at_rest();
}

#[test]
fn a_click_that_repaints_costs_one_write() {
    let (mut app, _, shade, _) = warmed();
    let ((), written) = count(|| app.update(|| shade.update(|s| *s += 1)));
    assert_eq!(written, BINDING_WRITE_OPS, "the write alone");
    app.settle();
    let (_, pressed) = count(|| button(&mut app, PointerPhase::Down, LIT));
    assert_eq!(pressed, PRESS_WRITE_OPS, "the press");
    let (wanted, released) = count(|| button(&mut app, PointerPhase::Up, LIT));
    assert!(wanted, "the write repaints");
    assert_eq!(released, BINDING_WRITE_OPS, "the release");
    assert!(app.frame());
    app.assert_steady();
}
