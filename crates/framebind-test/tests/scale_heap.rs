//! The heap operations of the frames of an animated scale, against an animated translation of
//! the same subtree. The counting allocator is this binary's global allocator, so it is its own
//! test binary.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, IconData, LayoutStyle, Offsets, PaintRect, Position, Rgba, ShadowStyle,
    Signal, TextStyle, Transform, Visual, signal,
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

/// The heap operations of one frame of an animated scale, which is those of an animated
/// translation: none. The write of the signal that moves it reuses its box, and the re-run of the
/// binding that reads it, the paint walk, the text and the icon add none (10 before 2026-12-17,
/// then 2 before 2026-12-18).
const SCALE_FRAME_OPS: u64 = 0;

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

/// What the holder holds besides the panel: a wrapping text and an icon are elements; a
/// canvas draws either shapes only or, as a canvas can, its own text and an icon.
#[derive(Clone, Copy)]
enum Canvas {
    Shapes,
    TextAndIcon,
}

/// A holder whose transform follows a signal (`transform` maps it), holding a bordered box
/// with a shadow, a wrapping text at a fractional position, an icon and a canvas, in a window
/// at `density` px per dp.
fn app_moving(
    density: f32,
    canvas: Canvas,
    transform: impl Fn(f32) -> Transform + 'static,
) -> (TestApp, Signal<f32>) {
    let out: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let given = Rc::clone(&out);
    let config = TestAppConfig {
        width_px: (400.0 * density) as u32,
        height_px: (800.0 * density) as u32,
        scale: density,
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        let amount = signal(0.0_f32);
        given.set(Some(amount));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let holder = cx.element();
            cx.bind_layout(holder, || placed(0.0, 0.0, 300.0, 300.0));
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
            let canvas = cx.canvas(placed(20.0, 120.0, 100.0, 40.0), move |p| {
                let (w, h) = p.size();
                p.fill_rect(PaintRect::new(0.0, 0.0, w, h), [4.0; 4], INK);
                if matches!(canvas, Canvas::TextAndIcon) {
                    p.text("Canvas text", (4.0, 4.0), &TextStyle::new(14.0), BOX);
                    p.icon(DOT, PaintRect::new(70.0, 8.0, 24.0, 24.0), BOX);
                }
            });
            cx.set_children(holder, &[panel, text, icon, canvas]);
            cx.bind_transform(holder, move || transform(amount.get()));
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
fn motion_ops(
    density: f32,
    canvas: Canvas,
    transform: impl Fn(f32) -> Transform + 'static,
) -> Vec<u64> {
    let (mut app, amount) = app_moving(density, canvas, transform);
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

fn scaling(v: f32) -> Transform {
    Transform::scale(0.9 + v / 4.0)
}

fn sliding(v: f32) -> Transform {
    Transform::translate(v * 100.0, 0.0)
}

#[test]
fn a_scale_costs_what_a_translation_costs() {
    let scale = motion_ops(1.0, Canvas::Shapes, scaling);
    let slide = motion_ops(1.0, Canvas::Shapes, sliding);
    assert_eq!(scale.len(), STEPS);
    assert_eq!(scale, slide, "the scale adds no heap operation");
    // The steady count is the signal write and the binding it re-runs, nothing of the walk.
    assert!(
        scale.windows(2).all(|w| w[0] == w[1]),
        "every frame of motion costs the same: {scale:?}"
    );
}

#[test]
fn a_scale_frame_makes_a_pinned_number_of_operations() {
    let scale = motion_ops(1.0, Canvas::Shapes, scaling);
    assert_eq!(scale[0], SCALE_FRAME_OPS, "{scale:?}");
}

/// The frame at which the scale reaches exactly 1 draws text and icons by the unscaled
/// arithmetic, from the origin's own sub-pixel position: its glyphs may need rasters of their
/// own, and its icon's quad is placed on whole pixels. The window's density and the text's
/// fractional position make both show: the frames before it make 0, this one 20.
const LANDING_FRAME_OPS: u64 = 20;

#[test]
fn the_frame_landing_on_one_is_pinned() {
    let (mut app, amount) = app_moving(2.625, Canvas::Shapes, Transform::scale);
    let mut now = app.now_ns();
    for value in [0.9, 0.94, 0.97, 0.99] {
        step_ops(&mut app, amount, &mut now, value);
    }
    let landing = step_ops(&mut app, amount, &mut now, 1.0);
    assert_eq!(landing, LANDING_FRAME_OPS);
    // Then nothing is drawn or asked for.
    app.assert_at_rest();
    app.assert_steady();
}

/// The heap operations of each frame of a canvas that draws text and an icon, moved by a scale
/// from 0.62 to 1.31. Its `Painter` maps with the scaled factor, so the canvas's text is laid
/// out again whenever its size crosses a step of the layout's size quantum and its icon's mask
/// is made again every 2 px: the frames above 0 are those. This is the recorded limit, pinned;
/// a translation of the same canvas costs nothing at every frame.
const CANVAS_SCALE_FRAME_OPS: [u64; STEPS] = [
    16, 0, 0, 11, 0, 0, 11, 0, 11, 0, 0, 0, 0, 0, 13, 0, 0, 12, 0, 11, 0, 0, 11, 0,
];

#[test]
fn a_canvas_text_and_icon_pay_per_scale_step() {
    let scale = motion_ops(1.0, Canvas::TextAndIcon, |v| {
        Transform::scale(0.5 + 3.0 * v)
    });
    let slide = motion_ops(1.0, Canvas::TextAndIcon, sliding);
    assert!(slide.iter().all(|&n| n == SCALE_FRAME_OPS), "{slide:?}");
    assert_eq!(scale, CANVAS_SCALE_FRAME_OPS);
}
