//! The heap operations of a frame that goes on with a layout cut at its 3 rounds (rule 11): the
//! ones of its own rounds and nothing more, the same in each such frame, and no frame at rest.
//! The counting allocator is this binary's global allocator, so it is its own test binary.
//! `framebind-core` forbids `unsafe` and cannot count, so this test lives here.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{App, BuildCx, Dimension, LayoutStyle, Signal, signal};
use framebind_test::heap::{self, CountingAllocator, count};
use framebind_test::painter;

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// The frames that go on after one that was cut.
const CONTINUED: usize = 8;

/// The heap operations of a continued frame: three rounds, each with the list of frame signals,
/// the write and a layout, then the last look at the signals (measured 2026-12-16 and pinned so
/// a change shows). The binding each write wakes touches no heap since the runtime keeps its
/// lists' room (62 before, 8 a round, 2026-12-17). 38 before each write reused its signal's box
/// (2026-12-18).
const CONTINUED_FRAME_OPS: u64 = 32;

/// The list of frame signals of one look at them: made and freed.
const LOOK_OPS: u64 = 2;

/// An app with a bar 1 dp wider than its last layout (up to `widest`) and, below it, a box as
/// tall as the signal given back.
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

/// Draws a frame: whether it asks for the next one, and its heap operations.
fn frame(app: &mut App) -> Option<(bool, u64)> {
    let (drawn, ops) = count(|| app.frame(0));
    let drawn = drawn?;
    let wants_next = drawn.wants_next;
    app.recycle_scene(drawn.scene);
    Some((wants_next, ops))
}

/// Draws frames until none is wanted, so that the kept lists have their room.
fn rest(app: &mut App) {
    for _ in 0..40 {
        if frame(app).is_none() {
            return;
        }
    }
    panic!("the app never rests");
}

/// The heap operations of one layout of [`app`]: of a frame that lays out and moves nothing
/// with a signal, less its paint and its one look at the signals.
fn layout_ops() -> u64 {
    let (mut app, height) = app(2.0);
    rest(&mut app);
    // The first change grows a kept list once.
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
    // The frame of the change runs the same rounds after a layout of its own.
    assert_eq!(changed, CONTINUED_FRAME_OPS + layout_ops());
}
