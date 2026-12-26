//! The heap operations of the hit outset (rule 11): a pointer sweeping across two boxes whose
//! hit outsets overlap makes none, over the boxes, their outsets and the place the outsets meet,
//! and asks for no frame. The counting allocator is this binary's global allocator, so it is
//! its own test binary. `framebind-core` forbids `unsafe` and cannot count, so these tests live
//! here.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, Edges, ElementId, LayoutStyle, Offsets, Position, Rgba, Visual,
};
use framebind_test::heap::{self, CountingAllocator, count};
use framebind_test::{TestApp, TestAppConfig};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const FILL: Rgba = Rgba(240, 240, 240, 255);

/// One dp is one px in this window, so a position in dp is the same number in px.
const SCALE: f32 = 1.0;

/// How far each box's hit area reaches past it, in dp.
const OUTSET_DP: f32 = 20.0;

/// The boxes are 100 dp square at these x positions, 20 dp apart: their outsets overlap from
/// x 120 to 140.
const LEFT_X: f32 = 20.0;
const RIGHT_X: f32 = 140.0;
const BOX_Y: f32 = 20.0;

/// A hover handler's calls into the box.
#[derive(Default)]
struct Entries {
    entered: Cell<u32>,
    left: Cell<u32>,
}

/// A 100 dp square at `(x, BOX_Y)` with a hit outset, whose quiet hover handler only counts.
fn outset_box(cx: &mut BuildCx, x: f32, seen: &Rc<Entries>) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(BOX_Y),
            ..Offsets::default()
        },
        width: Dimension::Dp(100.0),
        height: Dimension::Dp(100.0),
        ..LayoutStyle::default()
    });
    cx.bind_visual(e, || Visual::default().background(FILL));
    cx.set_hit_outset(e, Edges::all(OUTSET_DP));
    let seen = Rc::clone(seen);
    cx.on_hover_change(e, move |inside| {
        let count = if inside { &seen.entered } else { &seen.left };
        count.set(count.get() + 1);
    });
    e
}

/// Two boxes with overlapping outsets in a 400 dp window, drawn and at rest.
fn window() -> (TestApp, Rc<Entries>) {
    let seen = Rc::new(Entries::default());
    let given = Rc::clone(&seen);
    let config = TestAppConfig {
        width_px: 400,
        height_px: 400,
        scale: SCALE,
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let left = outset_box(cx, LEFT_X, &given);
            let right = outset_box(cx, RIGHT_X, &given);
            cx.set_children(root, &[left, right]);
            root
        }
    });
    assert!(heap::is_installed(), "the counting allocator counts");
    (app, seen)
}

#[test]
fn a_hover_across_overlapping_outsets_allocates_nothing() {
    let (mut app, seen) = window();
    let hover = |app: &mut TestApp, x: f32| {
        let at = app.now_ns();
        app.app_mut().hover(x * SCALE, (BOX_Y + 50.0) * SCALE, at)
    };
    // A first pass sets up what a hover keeps (the path list, the handler's call).
    for x in [0.0, 60.0, 130.0, 200.0, 290.0] {
        hover(&mut app, x);
        app.settle();
    }
    seen.entered.set(0);
    seen.left.set(0);
    // From the left outset, through the left box, the place the outsets meet, the right box
    // and its outset, to beyond it.
    for step in 0..75u16 {
        let x = f32::from(step) * 4.0;
        let (wanted, ops) = count(|| hover(&mut app, x));
        assert_eq!(ops, 0, "move to {x}");
        assert!(!wanted, "move to {x} wants no frame");
    }
    assert_eq!(
        (seen.entered.get(), seen.left.get()),
        (2, 2),
        "both outsets were entered"
    );
    app.assert_at_rest();
}
