//! A right click costs one write of `Env::press`, and what its handler does.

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

/// The box can also be tapped and its root dragged, so the press passes every recognizer.
const PRESS_WRITE_OPS: u64 = 0;

/// A release whose handler writes nothing.
const QUIET_RELEASE_OPS: u64 = 0;

/// A handler's signal write that reruns one binding.
const BINDING_WRITE_OPS: u64 = 0;

const SIDE_DP: f32 = 100.0;
/// The middles of the box whose handler writes nothing and of the one that repaints.
const QUIET: (f32, f32) = (50.0, 50.0);
const LIT: (f32, f32) = (50.0, 150.0);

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

/// The shade and the env, from the root's build.
type Made = Rc<Cell<Option<(Signal<u8>, Env)>>>;

/// The two boxes, one below the other, after each was clicked twice. Returns the app, the first
/// box's clicks, the second one's shade and the env.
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

/// Presses or releases the secondary button at (`x`, `y`) dp.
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
