//! The heap operations of a right click (rule 11 and guideline 48): its press and its release
//! make none, the handler's call included; a handler that writes a signal adds what any write
//! that reruns a binding costs. The counting allocator is this binary's global allocator, so it
//! is its own test binary. `framebind-core` forbids `unsafe` and cannot count, so these tests
//! live here.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, PointerButton, PointerEvent, PointerKind,
    PointerPhase, Rgba, Signal, Visual, signal,
};
use framebind_test::heap::{self, CountingAllocator, count};
use framebind_test::{TestApp, TestAppConfig};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// The heap operations of a right click on an element whose handler writes nothing: the hit path
/// is a kept list, the press is a field of the app, and the handler's call scope is used again.
const QUIET_CLICK_OPS: u64 = 0;

/// The heap operations of the handler's signal write, which reruns one binding: the runtime's
/// own cost, the same as for a write with no click.
const BINDING_WRITE_OPS: u64 = 8;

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

/// The two boxes in a 400 px window at 1 px per dp, at rest, after each was clicked twice, with
/// the clicks of the first and the shade of the second.
fn warmed() -> (TestApp, Rc<Cell<u32>>, Signal<u8>) {
    let clicks = Rc::new(Cell::new(0));
    let counted = Rc::clone(&clicks);
    let made: Rc<Cell<Option<Signal<u8>>>> = Rc::default();
    let out = Rc::clone(&made);
    let config = TestAppConfig {
        width_px: 400,
        height_px: 400,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        let shade = signal(0);
        out.set(Some(shade));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let quiet = square(cx, || Rgba(240, 240, 240, 255));
            cx.on_secondary_click(quiet, move |_, _| counted.set(counted.get() + 1));
            let lit = square(cx, move || Rgba(shade.get(), 30, 30, 255));
            cx.on_secondary_click(lit, move |_, _| shade.update(|s| *s += 1));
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
    (app, clicks, made.take().expect("built"))
}

/// The secondary button going down or up at (`x`, `y`) dp.
fn button(app: &mut TestApp, phase: PointerPhase, (x, y): (f32, f32)) -> bool {
    let event = PointerEvent::touch(phase, 0, x, y, app.now_ns())
        .with_kind(PointerKind::Mouse)
        .with_button(PointerButton::Secondary);
    app.app_mut().pointer(event)
}

#[test]
fn a_secondary_click_makes_no_heap_operation() {
    let (mut app, clicks, _) = warmed();
    for n in 3..20 {
        let (_, pressed) = count(|| button(&mut app, PointerPhase::Down, QUIET));
        let (_, released) = count(|| button(&mut app, PointerPhase::Up, QUIET));
        assert_eq!((pressed, released), (QUIET_CLICK_OPS, QUIET_CLICK_OPS));
        assert_eq!(clicks.get(), n, "the handler ran");
    }
    app.assert_at_rest();
}

#[test]
fn a_click_that_repaints_costs_one_write() {
    let (mut app, _, shade) = warmed();
    let ((), written) = count(|| app.update(|| shade.update(|s| *s += 1)));
    assert_eq!(written, BINDING_WRITE_OPS, "the write alone");
    app.settle();
    let (_, pressed) = count(|| button(&mut app, PointerPhase::Down, LIT));
    assert_eq!(pressed, QUIET_CLICK_OPS, "the press");
    let (wanted, released) = count(|| button(&mut app, PointerPhase::Up, LIT));
    assert!(wanted, "the write repaints");
    assert_eq!(released, BINDING_WRITE_OPS, "the release");
    assert!(app.frame());
    app.assert_steady();
}
