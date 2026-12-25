//! The heap operations of the frames of an animated darken, against an animated opacity of the
//! same subtree. The counting allocator is this binary's global allocator, so it is its own
//! test binary.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, IconData, LayoutStyle, Offsets, PaintRect, Position, Rgba, ShadowStyle,
    Signal, TextStyle, Visual, signal,
};
use framebind_test::heap::{CountingAllocator, count};
use framebind_test::{FRAME_NS, TestApp, TestAppConfig};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const INK: Rgba = Rgba(20, 30, 40, 255);
const BOX: Rgba = Rgba(200, 100, 50, 255);
const DOT: IconData = IconData::new("dot", 24.0, &["M4 4h16v16H4z"], None);

/// Frames of motion after the first.
const STEPS: usize = 24;

/// The heap operations of one frame of an animated darken, which is those of an animated
/// opacity: none. The write of the signal that moves it reuses its box, and the re-run of the
/// binding that reads it, the paint walk and the scene's conversion add none (10 before
/// 2026-12-17, then 2 before 2026-12-18).
const DARKEN_FRAME_OPS: u64 = 0;

fn placed(x: f32, y: f32, w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

/// A holder whose visual follows a signal (`visual` maps it), holding a bordered box with a
/// shadow, a wrapping text, an icon and a canvas.
fn app_moving(visual: impl Fn(f32) -> Visual + 'static) -> (TestApp, Signal<f32>) {
    let out: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let given = Rc::clone(&out);
    let config = TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        let amount = signal(0.0_f32);
        given.set(Some(amount));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let holder = cx.element();
            cx.bind_layout(holder, || placed(0.0, 0.0, 300.0, 300.0));
            cx.bind_visual(holder, move || visual(amount.get()).background(INK));
            let panel = cx.element();
            cx.bind_layout(panel, || placed(10.0, 10.0, 200.0, 200.0));
            cx.bind_visual(panel, || {
                Visual::default()
                    .background(BOX)
                    .radii([12.0; 4])
                    .border((2.0, INK))
                    .shadow(ShadowStyle::new(6.0, 8.0, Rgba(0, 0, 0, 90)))
            });
            let text = cx.text(
                || "A dialog's text that wraps onto several lines".to_owned(),
                || (TextStyle::new(16.0), INK),
            );
            cx.bind_layout(text, || placed(20.3, 20.7, 120.0, 80.0));
            let icon = cx.icon(DOT, 24.0, || INK);
            cx.bind_layout(icon, || placed(150.0, 20.0, 24.0, 24.0));
            let canvas = cx.canvas(placed(20.0, 120.0, 100.0, 40.0), |p| {
                let (w, h) = p.size();
                p.fill_rect(PaintRect::new(0.0, 0.0, w, h), [4.0; 4], INK);
            });
            cx.set_children(holder, &[panel, text, icon, canvas]);
            cx.set_children(root, &[holder]);
            root
        }
    });
    let amount = out.get().expect("built");
    (app, amount)
}

/// Draws one frame after writing `value`; the heap operations of the write and the frame.
fn step_ops(app: &mut TestApp, amount: Signal<f32>, now: &mut i64, value: f32) -> u64 {
    *now += FRAME_NS;
    let ((), n) = count(|| {
        app.update(|| amount.set(value));
        let frame = app.app_mut().frame(*now).expect("a frame of motion");
        app.app_mut().recycle_scene(frame.scene);
    });
    n
}

/// The heap operations of each frame of motion: the signal write and the frame it makes.
fn motion_ops(visual: impl Fn(f32) -> Visual + 'static) -> Vec<u64> {
    let (mut app, amount) = app_moving(visual);
    let mut now = app.now_ns();
    // The first frames build the text, the icon mask and the scene's room.
    for step in 1..=3 {
        step_ops(&mut app, amount, &mut now, step as f32 / 100.0);
    }
    let ops = (4..4 + STEPS)
        .map(|step| step_ops(&mut app, amount, &mut now, step as f32 / 100.0))
        .collect();
    // Once the value stops, nothing is drawn or asked for.
    app.assert_at_rest();
    app.assert_steady();
    ops
}

fn darkening(v: f32) -> Visual {
    Visual::default().darken(0.05 + v)
}

fn fading(v: f32) -> Visual {
    Visual::default().opacity(1.0 - v)
}

#[test]
fn a_darken_costs_what_an_opacity_costs() {
    let darken = motion_ops(darkening);
    let opacity = motion_ops(fading);
    assert_eq!(darken.len(), STEPS);
    assert_eq!(darken, opacity, "the darken adds no heap operation");
    assert!(
        darken.windows(2).all(|w| w[0] == w[1]),
        "every frame of motion costs the same: {darken:?}"
    );
}

#[test]
fn a_darken_frame_makes_the_pinned_operations() {
    let darken = motion_ops(darkening);
    assert_eq!(darken[0], DARKEN_FRAME_OPS, "{darken:?}");
}
