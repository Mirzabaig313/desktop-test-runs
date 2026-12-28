//! A layout that needs more than its 3 rounds goes on in the next frame. Such a frame costs its own
//! rounds and nothing more.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{App, BuildCx, Dimension, LayoutStyle, Signal, signal};
use framebind_test::heap::{self, CountingAllocator, count};
use framebind_test::painter;

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// How many frames go on after the one that was cut.
const CONTINUED: usize = 8;

/// Three rounds, each with the list of frame signals, the write and a layout, then a last look at
/// the signals.
const CONTINUED_FRAME_OPS: u64 = 32;

/// One look at the frame signals makes and frees their list.
const LOOK_OPS: u64 = 2;

/// A bar that grows by 1 dp with each layout, up to `widest`, and below it a box as tall as the
/// returned signal.
fn app(widest: f32) -> (App, Signal<f32>) {
    let slot: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let given = Rc::clone(&slot);
    let mut app = App::new(painter(), move || {
        let height = signal(10.0_f32);
        given.set(Some(height));
        move |cx: &mut BuildCx| {
            let (root, bar, below) = (cx.element(), cx.element(), cx.element());
            let frame = cx.frame_signal(bar);
            let sized = |w, h| LayoutStyle {
                width: Dimension::Dp(w),
                height: Dimension::Dp(h),
                shrink: 0.0,
                ..LayoutStyle::default()
            };
            cx.bind_layout(bar, move || sized((frame.get().w + 1.0).min(widest), 10.0));
            cx.bind_layout(below, move || sized(10.0, height.get()));
            cx.set_children(root, &[bar, below]);
            root
        }
    });
    assert!(heap::is_installed(), "the counting allocator counts");
    app.set_viewport(1000, 100, 1.0);
    (app, slot.take().expect("set while building"))
}

/// Draws a frame. Returns whether it asks for another, and its heap operations.
fn frame(app: &mut App) -> Option<(bool, u64)> {
    let (drawn, ops) = count(|| app.frame(0));
    let drawn = drawn?;
    let wants_next = drawn.wants_next;
    app.recycle_scene(drawn.scene);
    Some((wants_next, ops))
}

/// Draws frames until none is wanted.
fn rest(app: &mut App) {
    for _ in 0..40 {
        if frame(app).is_none() {
            return;
        }
    }
    panic!("the app never rests");
}

/// The cost of one layout of [`app`]: a frame that lays out without moving a signal, less its paint
/// and its look at the signals.
fn layout_ops() -> u64 {
    let (mut app, height) = app(2.0);
    rest(&mut app);
    // The first change grows a list that is kept.
    app.update(|| height.set(20.0));
    rest(&mut app);
    app.update(|| height.set(30.0));
    let (_, relaid) = frame(&mut app).expect("the change is drawn");
    app.repaint_all();
    let (_, repainted) = frame(&mut app).expect("repainted");
    relaid - repainted - LOOK_OPS
}

#[test]
fn continued_frame_costs_its_rounds() {
    let (mut app, height) = app(f32::MAX);
    rest(&mut app);
    app.update(|| height.set(20.0));
    let (_, changed) = frame(&mut app).expect("the change is drawn");
    for k in 1..=CONTINUED {
        let (wants_next, ops) = frame(&mut app).expect("a continued frame");
        assert_eq!(ops, CONTINUED_FRAME_OPS, "continued frame {k}");
        assert_eq!(wants_next, k < CONTINUED);
    }
    assert!(frame(&mut app).is_none(), "at rest");
    // The first frame has the same rounds after a layout of its own.
    assert_eq!(changed, CONTINUED_FRAME_OPS + layout_ops());
}
