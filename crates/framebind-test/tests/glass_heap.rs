//! The heap operations of a screen with glass (rule 11): a steady frame makes none, with a
//! secret under the glass and with more secrets than the walk keeps, and a still screen asks for
//! no frame. The counting allocator is this binary's global allocator, so it is its own test
//! binary. It runs with core's `glass` feature off (the fallback quads) and on.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, GlassModel, GlassStyle, LayoutStyle, MAX_GLASS_SECRETS, Offsets,
    PaintRect, Position, Rgba, ShadowStyle, Signal, TextStyle, Visual, signal,
};
use framebind_test::heap::{self, CountingAllocator, count};
use framebind_test::{FRAME_NS, TestApp, TestAppConfig};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const INK: Rgba = Rgba(20, 30, 40, 255);
const MODEL: GlassModel = GlassModel::IDENTITY
    .with_blur_dp(12.0)
    .with_lens((0.5, 24.0), (0.25, 12.0));
const GLASS: GlassStyle = GlassStyle::new(Rgba(255, 255, 255, 60), Rgba(240, 240, 242, 255))
    .with_model(MODEL, MODEL)
    .with_shadow(8.0, 16.0, 0.17)
    .with_border(0.5, INK);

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

fn text(cx: &mut BuildCx, at: (f32, f32), sensitive: bool) -> ElementId {
    let style = move || (TextStyle::new(12.0).with_sensitive(sensitive), INK);
    let e = cx.text(|| "Row".to_owned(), style);
    cx.bind_layout(e, move || placed(at.0, at.1, 80.0, 16.0));
    e
}

fn bar(cx: &mut BuildCx, y: f32) -> ElementId {
    let bar = cx.element();
    cx.bind_layout(bar, move || placed(0.0, y, 400.0, 56.0));
    cx.bind_visual(bar, || {
        let shadow = ShadowStyle::new(6.0, 8.0, Rgba(0, 0, 0, 90));
        Visual::default()
            .radii([12.0; 4])
            .shadow(shadow)
            .glass(GLASS)
    });
    let label = text(cx, (20.0, 20.0), false);
    cx.set_children(bar, &[label]);
    bar
}

/// Rows, `secrets` secret texts down the left, a canvas with a sensitive text, and two glass
/// bars over them.
fn screen(secrets: usize) -> TestApp {
    let config = TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let mut kids: Vec<ElementId> = (0..20)
                .map(|n| text(cx, (200.0, 40.0 * n as f32), false))
                .collect();
            kids.extend((0..secrets).map(|n| text(cx, (10.0, 24.0 * n as f32), true)));
            kids.push(cx.canvas(placed(300.0, 400.0, 80.0, 40.0), |p| {
                p.fill_rect(PaintRect::new(0.0, 0.0, 8.0, 8.0), [0.0; 4], INK);
                let style = TextStyle::new(12.0).with_sensitive(true);
                p.text("pin", (10.0, 4.0), &style, INK);
            }));
            kids.push(bar(cx, 0.0));
            kids.push(bar(cx, 740.0));
            cx.set_children(root, &kids);
            root
        }
    });
    assert!(heap::is_installed(), "the counting allocator counts");
    app
}

#[test]
fn steady_glass_frame_allocates_nothing() {
    // No secret under a bar, one under the top bar, and more than the walk keeps, whose warning
    // is given once.
    for secrets in [0, 1, MAX_GLASS_SECRETS + 4] {
        screen(secrets).assert_steady();
    }
}

#[test]
fn still_glass_screen_wants_no_frame() {
    let mut app = screen(1);
    app.settle();
    app.assert_at_rest();
}

/// The heap operations of each frame of an element whose visual, made by `visual`, follows a
/// signal: the write of the signal and the frame it makes.
fn motion_ops(visual: impl Fn(f32) -> Visual + 'static) -> Vec<u64> {
    let out: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let given = Rc::clone(&out);
    let mut app = TestApp::new(move || {
        let amount = signal(0.0_f32);
        given.set(Some(amount));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let bar = cx.element();
            cx.bind_layout(bar, || placed(0.0, 0.0, 300.0, 56.0));
            cx.bind_visual(bar, move || visual(amount.get()));
            cx.set_children(root, &[bar]);
            root
        }
    });
    let amount = out.get().expect("built");
    let mut now = app.now_ns();
    let mut step = |n: usize| {
        now += FRAME_NS;
        let ((), ops) = count(|| {
            app.update(|| amount.set(n as f32));
            let frame = app.app_mut().frame(now).expect("a frame of motion");
            app.app_mut().recycle_scene(frame.scene);
        });
        ops
    };
    for n in 1..=3 {
        step(n);
    }
    (4..16).map(step).collect()
}

#[test]
fn moving_glass_style_allocates_nothing_more() {
    // The runtime's cost of the write and the binding's rerun, which a moving colour pays too.
    let glass = motion_ops(|v| {
        let model = MODEL.with_blur_dp(v);
        Visual::default().glass(GLASS.with_model(model, model))
    });
    let plain = motion_ops(|v| Visual::default().background(INK).opacity(1.0 - v / 100.0));
    assert_eq!(glass, plain, "the glass adds no heap operation");
}
