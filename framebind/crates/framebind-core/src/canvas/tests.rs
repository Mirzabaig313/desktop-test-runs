//! The canvas element and its painter, checked at the `Scene` level (no GPU).

use crate::testing;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use framebind_layout::{Dimension, LayoutStyle, Offsets, Position};
use framebind_render::color::{Rgba, to_linear_premul};
use framebind_render::scene::Scene;
use framebind_text::{Font, TextPainter, TextStyle};

use super::{MAX_PAINTER_IMAGES, MAX_POLYLINE_POINTS, PaintRect, Painter, stats};
use crate::image::cache::tests::{Gate, TestDecoder, WAIT};
use crate::{App, BuildCx, Image, ImageFit, ShadowStyle, Signal, Transform, Visual, signal};

const FONT: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

const ROOT_BG: Rgba = Rgba(10, 20, 30, 255);
const INK: Rgba = Rgba(255, 255, 255, 255);
const RED: Rgba = Rgba(255, 0, 0, 200);
const SHADE: Rgba = Rgba(0, 0, 0, 128);

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

fn lin(c: Rgba) -> [f32; 4] {
    to_linear_premul(c)
}

/// An absolutely placed box at `(x, y)` dp, `w` × `h` dp.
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

/// An app whose root (a filled background) holds one canvas at (10, 20) dp, 100 × 50 dp,
/// painting with `paint`, at `scale`.
fn canvas_app(scale: f32, paint: impl Fn(&mut Painter<'_>) + 'static) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let c = cx.canvas(placed(10.0, 20.0, 100.0, 50.0), paint);
            cx.set_children(root, &[c]);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    app
}

/// The quads the canvas drew, in paint order. The root's background is the frame's clear
/// colour with nothing under it, so it is no quad (`Scene::set_clear_color`).
fn drawn_quads(scene: &Scene) -> Vec<framebind_render::instances::QuadInstance> {
    testing::instances(scene).quads
}

#[test]
fn a_canvas_paints_in_its_box_in_dp() {
    let mut app = canvas_app(2.0, |p| {
        assert_eq!(p.size(), (100.0, 50.0), "the box, in dp");
        p.fill_rect(PaintRect::new(0.0, 0.0, 10.0, 10.0), [0.0; 4], RED);
    });
    let frame = app.frame(0).expect("the first frame");
    let quads = drawn_quads(&frame.scene);
    assert_eq!(quads.len(), 1, "one quad: {quads:?}");
    // At the element's origin, (10, 20) dp, in px at scale 2; 10 dp square is 20 px.
    assert_eq!(quads[0].bounds, [20.0, 40.0, 20.0, 20.0]);
    assert_eq!(quads[0].fill, lin(RED));
    assert_eq!(quads[0].border_width, 0.0);
}

#[test]
fn a_canvas_is_clipped_to_its_box() {
    let mut app = canvas_app(2.0, |p| {
        p.fill_rect(PaintRect::new(-50.0, -50.0, 500.0, 500.0), [0.0; 4], RED);
        p.line((-10.0, 25.0), (300.0, 25.0), 2.0, RED);
    });
    let frame = app.frame(0).expect("the first frame");
    let inst = testing::instances(&frame.scene);
    let quads = drawn_quads(&frame.scene);
    assert_eq!(quads.len(), 1);
    // Drawn as asked, cut at the canvas's box (in px).
    assert_eq!(quads[0].bounds, [-80.0, -60.0, 1000.0, 1000.0]);
    assert_eq!(quads[0].clip, [20.0, 40.0, 200.0, 100.0]);
    assert_eq!(inst.lines.len(), 1);
    assert_eq!(inst.lines[0].clip, [20.0, 40.0, 200.0, 100.0]);
    // What is outside the clip in px, wholly, is dropped.
    let mut app = canvas_app(1.0, |p| {
        p.fill_rect(PaintRect::new(200.0, 0.0, 10.0, 10.0), [0.0; 4], RED);
    });
    let frame = app.frame(0).expect("the first frame");
    assert_eq!(drawn_quads(&frame.scene).len(), 0);
}

#[test]
fn a_canvas_repaints_when_a_signal_it_read_changes_and_requests_no_layout() {
    let width: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let other: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let runs = Rc::new(Cell::new(0));
    let (w, o, r) = (width.clone(), other.clone(), runs.clone());
    let mut app = App::new(painter(), move || {
        let wide = signal(10.0_f32);
        let unrelated = signal(0_u32);
        w.set(Some(wide));
        o.set(Some(unrelated));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let c = cx.canvas(placed(10.0, 20.0, 100.0, 50.0), move |p| {
                r.set(r.get() + 1);
                p.fill_rect(PaintRect::new(0.0, 0.0, wide.get(), 10.0), [0.0; 4], RED);
            });
            cx.set_children(root, &[c]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let first = app.frame(0).expect("the first frame");
    assert_eq!(
        drawn_quads(&first.scene)[0].bounds,
        [10.0, 20.0, 10.0, 10.0]
    );
    assert!(app.frame(16).is_none(), "nothing changed: no frame");
    let (layouts, painted) = (app.layout_passes(), runs.get());
    assert_eq!(painted, 1);

    // An unrelated change neither paints nor runs the callback.
    let unrelated = other.get().expect("built");
    app.update(|| unrelated.set(1));
    assert!(
        app.frame(32).is_none(),
        "an unrelated change paints nothing"
    );
    assert_eq!(runs.get(), painted);

    // The signal the callback read: a repaint with the new width, and no layout pass.
    let wide = width.get().expect("built");
    let _ = app.take_accessibility_change();
    app.update(|| wide.set(30.0));
    let frame = app.frame(48).expect("the canvas repaints");
    assert_eq!(
        drawn_quads(&frame.scene)[0].bounds,
        [10.0, 20.0, 30.0, 10.0]
    );
    assert_eq!(app.layout_passes(), layouts, "a repaint, never a relayout");
    assert_eq!(runs.get(), painted + 1, "the callback ran once more");
    assert!(
        !app.take_accessibility_change(),
        "nothing a screen reader sees changed"
    );
    assert!(app.frame(64).is_none(), "and then nothing more");
    // Read again after the repaint: a second change repaints too.
    app.update(|| wide.set(40.0));
    let frame = app.frame(80).expect("the canvas repaints again");
    assert_eq!(
        drawn_quads(&frame.scene)[0].bounds,
        [10.0, 20.0, 40.0, 10.0]
    );
}

#[test]
fn an_empty_paint_draws_nothing() {
    let mut app = canvas_app(2.0, |_| {});
    let frame = app.frame(0).expect("the first frame");
    // Nothing: the root's background is the clear colour, not a quad.
    assert_eq!(frame.clear, ROOT_BG);
    assert_eq!(frame.scene.instance_counts(), [0; 7]);
}

#[test]
fn bad_geometry_is_dropped() {
    let nan = f32::NAN;
    let inf = f32::INFINITY;
    let clipped = Rc::new(Cell::new(false));
    let c = clipped.clone();
    let mut app = canvas_app(2.0, move |p| {
        let ok = PaintRect::new(0.0, 0.0, 10.0, 10.0);
        for bad in [
            PaintRect::new(nan, 0.0, 10.0, 10.0),
            PaintRect::new(0.0, inf, 10.0, 10.0),
            PaintRect::new(0.0, 0.0, -10.0, 10.0),
            PaintRect::new(0.0, 0.0, 10.0, nan),
            PaintRect::new(0.0, 0.0, inf, 10.0),
        ] {
            p.fill_rect(bad, [0.0; 4], RED);
            p.stroke_rect(bad, [0.0; 4], 1.0, RED);
            p.shadow(
                bad,
                0.0,
                ShadowStyle {
                    dy: 1.0,
                    blur: 2.0,
                    color: SHADE,
                },
            );
            p.with_clip(bad, |_| c.set(true));
        }
        // Bad radii, stroke widths, line ends and shadow styles.
        p.fill_rect(ok, [nan, 0.0, 0.0, 0.0], RED);
        p.fill_rect(ok, [0.0, -1.0, 0.0, 0.0], RED);
        p.stroke_rect(ok, [0.0; 4], -1.0, RED);
        p.stroke_rect(ok, [0.0; 4], nan, RED);
        p.stroke_rect(ok, [0.0; 4], 0.0, RED);
        p.shadow(
            ok,
            0.0,
            ShadowStyle {
                dy: nan,
                blur: 2.0,
                color: SHADE,
            },
        );
        p.shadow(
            ok,
            0.0,
            ShadowStyle {
                dy: 1.0,
                blur: -2.0,
                color: SHADE,
            },
        );
        for radius in [nan, -1.0, inf] {
            p.shadow(
                ok,
                radius,
                ShadowStyle {
                    dy: 1.0,
                    blur: 2.0,
                    color: SHADE,
                },
            );
        }
        p.line((nan, 0.0), (10.0, 10.0), 2.0, RED);
        p.line((0.0, 0.0), (10.0, inf), 2.0, RED);
        p.line((0.0, 0.0), (10.0, 10.0), -2.0, RED);
        p.line((0.0, 0.0), (10.0, 10.0), nan, RED);
        p.polyline(&[(0.0, 0.0), (nan, 1.0), (2.0, inf)], 2.0, RED);
        p.polyline(&[(0.0, 0.0)], 2.0, RED);
        p.polyline(&[], 2.0, RED);
        p.text("Hi", (nan, 0.0), &TextStyle::new(16.0), INK);
        p.text("Hi", (0.0, inf), &TextStyle::new(16.0), INK);
        // A transparent colour draws nothing.
        let clear = Rgba(255, 0, 0, 0);
        p.fill_rect(ok, [0.0; 4], clear);
        p.stroke_rect(ok, [0.0; 4], 1.0, clear);
        p.line((0.0, 0.0), (10.0, 10.0), 2.0, clear);
        p.shadow(
            ok,
            0.0,
            ShadowStyle {
                dy: 1.0,
                blur: 2.0,
                color: clear,
            },
        );
        p.text("Hi", (0.0, 0.0), &TextStyle::new(16.0), clear);
    });
    let frame = app.frame(0).expect("the first frame");
    // The root's background is the clear colour, not a quad: nothing at all.
    assert_eq!(frame.scene.instance_counts(), [0; 7], "nothing drawn");
    assert!(!clipped.get(), "a bad clip runs nothing inside it");
}

#[test]
fn a_polyline_is_capped_at_4096_points() {
    assert_eq!(MAX_POLYLINE_POINTS, 4096);
    let points: Vec<(f32, f32)> = (0..5_000)
        .map(|i| ((i % 100) as f32, (i / 100) as f32))
        .collect();
    let mut app = canvas_app(1.0, move |p| p.polyline(&points, 1.0, RED));
    let frame = app.frame(0).expect("the first frame");
    let lines = testing::instances(&frame.scene).lines;
    // 4,096 points make 4,095 segments; the rest are ignored.
    assert_eq!(lines.len(), MAX_POLYLINE_POINTS - 1);
    // Each segment joins two points in order, in px from the canvas's origin (10, 20).
    assert_eq!(lines[0].points, [10.0, 20.0, 11.0, 20.0]);
    assert_eq!(lines[0].half_width, 0.5);
}

#[test]
fn opacity_and_transform_apply_to_canvas_drawing() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let holder = cx.element();
            cx.bind_layout(holder, || placed(10.0, 20.0, 200.0, 200.0));
            cx.bind_visual(holder, || Visual::default().opacity(0.5));
            cx.bind_transform(holder, || Transform::translate(5.0, 7.0));
            let c = cx.canvas(placed(0.0, 0.0, 100.0, 50.0), |p| {
                p.fill_rect(PaintRect::new(1.0, 2.0, 10.0, 10.0), [3.0; 4], RED);
                p.line((0.0, 0.0), (10.0, 0.0), 2.0, RED);
            });
            // The canvas's own opacity multiplies in too.
            cx.bind_visual(c, || Visual::default().opacity(0.5));
            cx.set_children(holder, &[c]);
            cx.set_children(root, &[holder]);
            root
        }
    });
    app.set_viewport(800, 1600, 2.0);
    let frame = app.frame(0).expect("the first frame");
    let quads = drawn_quads(&frame.scene);
    assert_eq!(quads.len(), 1);
    // Origin (10 + 5, 20 + 7) dp, plus (1, 2) dp, at scale 2.
    assert_eq!(quads[0].bounds, [32.0, 58.0, 20.0, 20.0]);
    assert_eq!(quads[0].radii, [6.0; 4]);
    // Alpha 200 × 0.5 × 0.5.
    assert_eq!(quads[0].fill, lin(Rgba(255, 0, 0, 50)));
    let line = testing::instances(&frame.scene).lines[0];
    assert_eq!(line.points, [30.0, 54.0, 50.0, 54.0]);
    assert_eq!(line.color, lin(Rgba(255, 0, 0, 50)));
    // Clipped to where the box is drawn, translated with it.
    assert_eq!(quads[0].clip, [30.0, 54.0, 200.0, 100.0]);
}

#[test]
fn the_painter_maps_each_shape_to_the_scene() {
    let mut app = canvas_app(2.0, |p| {
        let r = PaintRect::new(10.0, 5.0, 20.0, 10.0);
        p.shadow(
            r,
            4.0,
            ShadowStyle {
                dy: 3.0,
                blur: 2.0,
                color: SHADE,
            },
        );
        p.stroke_rect(r, [1.0, 2.0, 3.0, 4.0], 1.5, RED);
        p.with_clip(PaintRect::new(0.0, 0.0, 40.0, 30.0), |p| {
            // Coordinates inside stay the canvas's.
            p.fill_rect(PaintRect::new(30.0, 0.0, 20.0, 10.0), [0.0; 4], INK);
        });
        p.polyline(&[(0.0, 0.0), (10.0, 10.0), (20.0, 0.0)], 2.0, RED);
    });
    let frame = app.frame(0).expect("the first frame");
    let inst = testing::instances(&frame.scene);
    // The shadow: moved down by dy, the radius for every corner, sizes in px.
    assert_eq!(inst.shadows.len(), 1);
    assert_eq!(inst.shadows[0].bounds, [40.0, 56.0, 40.0, 20.0]);
    assert_eq!((inst.shadows[0].radius, inst.shadows[0].blur), (8.0, 4.0));
    assert_eq!(inst.shadows[0].color, lin(SHADE));
    let quads = drawn_quads(&frame.scene);
    assert_eq!(quads.len(), 2);
    // The stroke: a border inside the rect, nothing filled.
    assert_eq!(quads[0].bounds, [40.0, 50.0, 40.0, 20.0]);
    assert_eq!(quads[0].radii, [2.0, 4.0, 6.0, 8.0]);
    assert_eq!(quads[0].fill, [0.0; 4]);
    assert_eq!((quads[0].border_width, quads[0].border), (3.0, lin(RED)));
    // The clip, intersected with the canvas's box.
    assert_eq!(quads[1].bounds, [80.0, 40.0, 40.0, 20.0]);
    assert_eq!(quads[1].clip, [20.0, 40.0, 80.0, 60.0]);
    // Two segments, and the clip is the canvas's again after `with_clip`.
    assert_eq!(inst.lines.len(), 2);
    assert_eq!(inst.lines[0].points, [20.0, 40.0, 40.0, 60.0]);
    assert_eq!(inst.lines[1].points, [40.0, 60.0, 60.0, 40.0]);
    assert_eq!(inst.lines[1].clip, [20.0, 40.0, 200.0, 100.0]);
}

#[test]
fn painter_text_draws_glyphs_at_the_position() {
    let at = |font_scale: f32| {
        let mut app = canvas_app(2.0, |p| {
            p.text("Hi\nthere", (30.0, 10.0), &TextStyle::new(16.0), INK);
        });
        app.set_font_scale(font_scale);
        let frame = app.frame(0).expect("the first frame");
        testing::instances(&frame.scene).glyphs
    };
    let glyphs = at(1.0);
    // "Hi" and an ellipsis: one line, cut at the line break.
    assert!((2..=3).contains(&glyphs.len()), "{glyphs:?}");
    // The first glyph starts at the position: (10 + 30, 20 + 10) dp, in px at scale 2.
    let first = glyphs[0];
    assert!(
        first.bounds[0] >= 80.0 && first.bounds[0] < 80.0 + 4.0,
        "{first:?}"
    );
    for g in &glyphs {
        assert_eq!(g.color, lin(INK));
        // Within one 16 dp line below it.
        assert!(g.bounds[1] >= 60.0, "{g:?}");
        assert!(
            g.bounds[1] + g.bounds[3] <= 60.0 + 2.0 * 16.0 * 1.5,
            "{g:?}"
        );
    }
    let lowest = |g: &[framebind_render::instances::GlyphInstance]| {
        g.iter()
            .map(|g| g.bounds[1] + g.bounds[3])
            .fold(0.0_f32, f32::max)
    };
    assert!(lowest(&glyphs) <= 60.0 + 2.0 * 16.0 * 1.5, "one line only");
    // The user's font scale applies, as it does to text elements.
    let tall = |g: &[framebind_render::instances::GlyphInstance]| {
        g.iter().map(|g| g.bounds[3]).fold(0.0_f32, f32::max)
    };
    let ratio = tall(&at(2.0)) / tall(&glyphs);
    assert!((1.8..=2.2).contains(&ratio), "{ratio}");
}

#[test]
fn painter_measures_text_as_it_draws_it() {
    type Sizes = [(f32, f32); 3];
    let measured: Rc<Cell<Sizes>> = Rc::default();
    let m = measured.clone();
    let mut app = canvas_app(2.0, move |p| {
        let style = TextStyle::new(16.0);
        let (w, _) = p.size();
        let size = p.measure_text("Hi", &style);
        // Right-aligned: it ends at the box's right edge.
        p.text("Hi", (w - size.0, 0.0), &style, INK);
        let empty = p.measure_text("", &style);
        let bad = p.measure_text("Hi", &TextStyle::new(f32::NAN));
        m.set([size, empty, bad]);
    });
    let mut now = 0;
    let mut draw = |app: &mut App| {
        now += 16_666_667;
        app.repaint_all();
        testing::instances(&app.frame(now).expect("invalidated").scene).glyphs
    };
    let glyphs = draw(&mut app);
    let [(w, line), empty, bad] = measured.get();
    assert_eq!((empty, bad), ((0.0, 0.0), (0.0, 0.0)), "nothing to measure");
    let style = TextStyle::new(16.0);
    assert!(
        (line - 16.0 * style.line_height).abs() < 0.5,
        "a 16 dp line: {line}"
    );
    assert!(w > 8.0 && w < 32.0, "two letters at 16 dp: {w}");
    // Drawn where the width put it: the canvas's right edge is at (10 + 100) dp, 220 px.
    assert_eq!(glyphs.len(), 2, "{glyphs:?}");
    let left = glyphs.iter().map(|g| g.bounds[0]).fold(f32::MAX, f32::min);
    let right = glyphs
        .iter()
        .map(|g| g.bounds[0] + g.bounds[2])
        .fold(0.0_f32, f32::max);
    assert!(left >= 220.0 - 2.0 * w - 1.0, "{left}");
    assert!(right <= 220.0 + 1.0 && right > 220.0 - 6.0, "{right}");

    // A steady canvas measures and draws without laying anything out again.
    let laid = stats().text_layouts;
    draw(&mut app);
    draw(&mut app);
    assert_eq!(stats().text_layouts, laid);

    // The user's font scale applies, as it does to what `text` draws.
    app.set_font_scale(2.0);
    draw(&mut app);
    let [(w2, line2), ..] = measured.get();
    assert!((w2 / w - 2.0).abs() < 0.2, "{w} then {w2}");
    assert!((line2 / line - 2.0).abs() < 0.1, "{line} then {line2}");
}

/// A steady canvas allocates nothing per frame. `framebind-core` forbids `unsafe`, so it cannot
/// count heap operations with a counting allocator (`framebind-render`'s `alloc_count`); instead each
/// step of a canvas's paint that could touch the heap is pinned: no reactive node is made, no
/// subscription is added, no text is laid out again, and the scene, recycled, never grows.
#[test]
fn a_steady_canvas_allocates_nothing_per_frame() {
    let level: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let l = level.clone();
    let points: Vec<(f32, f32)> = (0..64).map(|i| (i as f32, (i % 7) as f32)).collect();
    let mut app = App::new(painter(), move || {
        let value = signal(0.5_f32);
        l.set(Some(value));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let dark = cx.env().dark;
            let c = cx.canvas(placed(10.0, 20.0, 100.0, 50.0), move |p| {
                let ink = if dark.get() { INK } else { RED };
                let (w, h) = p.size();
                p.shadow(
                    PaintRect::new(0.0, 0.0, w, h),
                    4.0,
                    ShadowStyle {
                        dy: 1.0,
                        blur: 2.0,
                        color: SHADE,
                    },
                );
                p.fill_rect(PaintRect::new(0.0, 0.0, w * value.get(), h), [4.0; 4], ink);
                p.stroke_rect(PaintRect::new(0.0, 0.0, w, h), [4.0; 4], 1.0, ink);
                p.with_clip(PaintRect::new(0.0, 0.0, w / 2.0, h), |p| {
                    p.polyline(&points, 1.0, ink);
                });
                p.line((0.0, h), (w, 0.0), 2.0, ink);
                p.text("42%", (4.0, 4.0), &TextStyle::new(12.0), ink);
            });
            cx.set_children(root, &[c]);
            root
        }
    });
    app.set_viewport(400, 800, 2.0);
    let value = level.get().expect("built");
    let mut now = 0;
    let mut frame = |app: &mut App| {
        now += 16_666_667;
        app.repaint_all();
        let drawn = app.frame(now).expect("invalidated");
        let counts = drawn.scene.instance_counts();
        let room = drawn.scene.instance_capacities();
        app.recycle_scene(drawn.scene);
        (counts, room)
    };
    // Warm up: the first frames lay the text out, subscribe the reads, grow the scene.
    frame(&mut app);
    let (counts, room) = frame(&mut app);
    let nodes = app.live_reactive_nodes();
    let before = stats();
    for _ in 0..10 {
        assert_eq!(
            frame(&mut app),
            (counts, room),
            "the same scene, in the same room"
        );
    }
    let after = stats();
    assert_eq!(app.live_reactive_nodes(), nodes, "no reactive node made");
    assert_eq!(
        after.text_layouts, before.text_layouts,
        "no text laid out again"
    );
    assert_eq!(
        after.subscriptions, before.subscriptions,
        "no read subscribed again"
    );
    assert!(
        before.subscriptions >= 2,
        "the reads are subscribed: {before:?}"
    );
    assert!(
        before.paints >= 2 && after.paints == before.paints + 10,
        "{after:?}"
    );
    // A change lays nothing out again either: only the fill moves.
    app.update(|| value.set(0.25));
    let (changed, _) = frame(&mut app);
    assert_eq!(changed, counts);
    assert_eq!(stats().text_layouts, before.text_layouts);
}

#[test]
fn a_canvas_follows_the_theme_and_keeps_no_children() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let dark = cx.env().dark;
            let c = cx.canvas(placed(10.0, 20.0, 100.0, 50.0), move |p| {
                let ink = if dark.get() { INK } else { RED };
                p.fill_rect(PaintRect::new(0.0, 0.0, 10.0, 10.0), [0.0; 4], ink);
            });
            // A leaf: children given to it are not kept.
            let child = cx.element();
            cx.bind_visual(child, || Visual::default().background(INK));
            cx.set_children(c, &[child]);
            cx.set_children(root, &[c]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let frame = app.frame(0).expect("the first frame");
    let quads = drawn_quads(&frame.scene);
    assert_eq!(quads.len(), 1, "no child painted: {quads:?}");
    assert_eq!(quads[0].fill, lin(RED));
    let layouts = app.layout_passes();
    app.set_system_dark(true);
    let frame = app.frame(16).expect("a theme switch repaints");
    assert_eq!(drawn_quads(&frame.scene)[0].fill, lin(INK));
    assert_eq!(app.layout_passes(), layouts);
}

#[test]
fn clearing_text_caches_lays_canvas_text_out_again() {
    let mut app = canvas_app(1.0, |p| {
        p.text(
            "secret",
            (0.0, 0.0),
            &TextStyle::new(16.0).with_sensitive(true),
            INK,
        );
    });
    let mut now = 0;
    let mut draw = |app: &mut App| {
        now += 16_666_667;
        app.repaint_all();
        testing::instances(&app.frame(now).expect("invalidated").scene)
            .glyphs
            .len()
    };
    let shown = draw(&mut app);
    assert!(shown > 0);
    let laid = stats().text_layouts;
    draw(&mut app);
    assert_eq!(stats().text_layouts, laid, "kept between frames");
    let wipes = crate::element::wipes();
    app.clear_text_caches();
    assert!(
        crate::element::wipes() > wipes,
        "the secret's copy is wiped"
    );
    assert_eq!(draw(&mut app), shown);
    assert_eq!(stats().text_layouts, laid + 1, "laid out again");
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "may only read")]
fn a_paint_that_sets_a_signal_panics_in_debug_builds() {
    let mut app = App::new(painter(), || {
        let n = signal(0_u32);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let c = cx.canvas(placed(0.0, 0.0, 10.0, 10.0), move |_| n.set(1));
            cx.set_children(root, &[c]);
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    let _ = app.frame(0);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "may only read")]
fn a_paint_that_creates_a_signal_panics_in_debug_builds() {
    let mut app = canvas_app(1.0, |_| {
        let _ = signal(0_u32);
    });
    let _ = app.frame(0);
}

/// An app with one canvas at (10, 20) dp, 100 × 50 dp, painting with `paint`, at scale 1,
/// whose root is made by `setup` inside the app's runtime first (to make signals).
fn app_with<S: 'static>(
    setup: impl FnOnce() -> S + 'static,
    paint: impl Fn(&S, &mut Painter<'_>) + 'static,
) -> App {
    let mut app = App::new(painter(), move || {
        let state = setup();
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let c = cx.canvas(placed(10.0, 20.0, 100.0, 50.0), move |p| paint(&state, p));
            cx.set_children(root, &[c]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app
}

/// Fix round 1 (Important 1): `frame_time` is made with the app, so a canvas that is the first
/// to read it reads, and creates nothing (which debug builds refuse in a paint callback).
#[test]
fn a_canvas_may_be_the_first_to_read_the_frame_time() {
    let seen = Rc::new(Cell::new(-1_i64));
    let s = seen.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let s = s.clone();
            let c = cx.canvas(placed(0.0, 0.0, 10.0, 10.0), move |p| {
                let t = crate::frame_time().get();
                s.set(t);
                p.fill_rect(PaintRect::new(0.0, 0.0, 1.0, 1.0), [0.0; 4], RED);
            });
            cx.set_children(root, &[c]);
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    app.frame(1_000).expect("the first frame");
    assert_eq!(seen.get(), 1_000);
    // The frame time asks for no frame by itself; a frame the host draws repaints the canvas.
    assert!(
        app.frame(17_000).is_some(),
        "a frame tick repaints the canvas"
    );
    assert_eq!(seen.get(), 17_000);
}

/// Fix round 1 (Important 2): a paint subscribes to what it reads now, not to what an earlier
/// paint read. The branch here is no signal (as a branch on the canvas's size is not), so
/// nothing but the next paint can drop the read it no longer makes.
#[test]
fn a_branch_no_longer_read_does_not_repaint() {
    let inner_out: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let out = inner_out.clone();
    let branch = Rc::new(Cell::new(true));
    let b = branch.clone();
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    let mut app = app_with(
        move || {
            let inner = signal(0_u32);
            out.set(Some(inner));
            inner
        },
        move |&inner, p| {
            r.set(r.get() + 1);
            let w = if b.get() { inner.get() as f32 } else { 5.0 };
            p.fill_rect(PaintRect::new(0.0, 0.0, w + 1.0, 1.0), [0.0; 4], RED);
        },
    );
    let inner = inner_out.get().expect("built");
    app.frame(0).expect("the first frame");
    app.update(|| inner.set(3));
    assert!(app.frame(16).is_some(), "read under the branch: a repaint");
    branch.set(false);
    app.repaint_all();
    app.frame(32).expect("invalidated");
    let painted = runs.get();
    assert_eq!(stats().subscriptions, 0, "nothing read this time");
    app.update(|| inner.set(4));
    assert!(app.frame(48).is_none(), "no longer read: no repaint");
    assert_eq!(runs.get(), painted);
}

/// Fix round 1 (Important 2): a canvas reading short-lived signals holds no edges to the dead
/// ones: its sources stay what its last paint read.
#[test]
fn the_source_count_stays_bounded_across_1000_created_and_disposed_signals() {
    let current: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let c = current.clone();
    let mut app = app_with(
        || (),
        move |(), p| {
            let n = c.get().map_or(0, |s| s.get());
            p.fill_rect(
                PaintRect::new(0.0, 0.0, 1.0 + n as f32 % 3.0, 1.0),
                [0.0; 4],
                RED,
            );
        },
    );
    let mut scope: Option<crate::Scope> = None;
    for i in 0..1_000_u32 {
        let made = app.update(|| {
            let s = crate::create_root_scope();
            let sig = s.run(|| signal(i));
            (s, sig)
        });
        current.set(Some(made.1));
        if let Some(old) = scope.replace(made.0) {
            app.update(|| old.dispose());
        }
        app.repaint_all();
        app.frame(i64::from(i) * 16).expect("invalidated");
        assert!(stats().subscriptions <= 1, "frame {i}: {:?}", stats());
    }
}

/// Fix round 1 (Minor 4): a paint callback may not make a scope or register a cleanup, which
/// would pile up in its binding's scope every frame.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "may only read")]
fn a_paint_that_creates_a_scope_panics_in_debug_builds() {
    let mut app = canvas_app(1.0, |_| {
        let _ = crate::create_scope(None);
    });
    let _ = app.frame(0);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "may only read")]
fn a_paint_that_registers_a_cleanup_panics_in_debug_builds() {
    let mut app = canvas_app(1.0, |_| crate::on_cleanup(|| {}));
    let _ = app.frame(0);
}

/// The runtime's own run scope for a memo read for the first time is the one node a paint may
/// cause.
#[test]
fn a_memo_read_first_in_a_paint_is_computed() {
    let mut app = app_with(
        || {
            let base = signal(4.0_f32);
            (base, crate::memo(move || base.get() * 2.0))
        },
        |&(_, doubled), p| {
            p.fill_rect(PaintRect::new(0.0, 0.0, doubled.get(), 1.0), [0.0; 4], RED);
        },
    );
    let frame = app.frame(0).expect("the first frame");
    assert_eq!(drawn_quads(&frame.scene)[0].bounds[2], 8.0);
}

/// Fix round 1 (Minor 5): a label that fades through alpha 0 keeps its slot, so neither it
/// nor the labels after it are laid out again; a text measured and then drawn is laid out
/// once.
#[test]
fn text_slots_do_not_depend_on_what_shows_and_a_measured_text_is_laid_out_once() {
    let alpha: Rc<Cell<Option<Signal<u8>>>> = Rc::default();
    let out = alpha.clone();
    let mut app = app_with(
        move || {
            let a = signal(255_u8);
            out.set(Some(a));
            a
        },
        |&a, p| {
            let style = TextStyle::new(12.0);
            // Measure two labels, then draw both: the chart's pattern.
            let (w1, _) = p.measure_text("1.0", &style);
            let (w0, _) = p.measure_text("0.0", &style);
            p.text(
                "1.0",
                (90.0 - w1, 0.0),
                &style,
                Rgba(255, 255, 255, a.get()),
            );
            p.text("0.0", (90.0 - w0, 30.0), &style, INK);
            p.text("later", (0.0, 15.0), &style, INK);
        },
    );
    let before = stats().text_layouts;
    app.frame(0).expect("the first frame");
    assert_eq!(
        stats().text_layouts,
        before + 3,
        "\"1.0\", \"0.0\" and \"later\", each once"
    );
    let a = alpha.get().expect("built");
    for (n, value) in [0_u8, 255].into_iter().enumerate() {
        app.update(|| a.set(value));
        app.frame(16 * (n as i64 + 1)).expect("repainted");
    }
    assert_eq!(
        stats().text_layouts,
        before + 3,
        "faded out and in: nothing laid out again"
    );
}

/// Huge finite input reaches the scene finite and held to ±MAX_DP × the scale.
#[test]
fn huge_finite_input_stays_finite_and_bounded() {
    let max = f32::MAX;
    let big = 1e30_f32;
    let mut app = canvas_app(2.0, move |p| {
        for v in [max, big, -max, -big] {
            p.fill_rect(PaintRect::new(v, v, max, big), [max; 4], RED);
            p.stroke_rect(PaintRect::new(0.0, 0.0, 10.0, 10.0), [big; 4], max, RED);
            p.line((v, 0.0), (0.0, v), big, RED);
            p.polyline(&[(v, v), (0.0, 0.0), (max, -max)], max, RED);
            let shade = ShadowStyle {
                dy: v,
                blur: max,
                color: SHADE,
            };
            p.shadow(PaintRect::new(v, 0.0, big, max), max, shade);
            p.text("Hi", (v, v), &TextStyle::new(16.0), INK);
        }
        // Radii larger than the rect, and a zero-length line (a dot).
        p.fill_rect(PaintRect::new(0.0, 0.0, 4.0, 4.0), [50.0; 4], RED);
        p.line((5.0, 5.0), (5.0, 5.0), 3.0, RED);
    });
    let frame = app.frame(0).expect("the first frame");
    let bound = crate::MAX_DP * 2.0;
    let ok = |vals: &[f32]| vals.iter().all(|v| v.is_finite() && v.abs() <= bound);
    let inst = testing::instances(&frame.scene);
    for q in &inst.quads {
        assert!(
            ok(&q.bounds) && ok(&q.radii) && ok(&[q.border_width]),
            "{q:?}"
        );
    }
    for l in &inst.lines {
        assert!(ok(&l.points) && ok(&[l.half_width]), "{l:?}");
    }
    for s in &inst.shadows {
        assert!(ok(&s.bounds) && ok(&[s.radius, s.blur]), "{s:?}");
    }
    for g in &inst.glyphs {
        assert!(ok(&g.bounds), "{g:?}");
    }
    // The dot is drawn: a zero-length line, 3 dp across, at (10 + 5, 20 + 5) dp.
    let dot = inst
        .lines
        .iter()
        .find(|l| l.points == [30.0, 50.0, 30.0, 50.0])
        .expect("the dot");
    assert_eq!(dot.half_width, 3.0);
}

/// Fix round 1 (Minor 7): one painter text lays out at most `MAX_PAINTER_TEXT_CHARS` chars,
/// cut on a char boundary.
#[test]
fn a_painter_text_is_capped_at_4096_chars() {
    use super::MAX_PAINTER_TEXT_CHARS;
    assert_eq!(MAX_PAINTER_TEXT_CHARS, 4096);
    let exact: String = "é".repeat(MAX_PAINTER_TEXT_CHARS);
    let longer = format!("{exact}{}", "W".repeat(500));
    let sizes: Rc<Cell<[(f32, f32); 2]>> = Rc::default();
    let s = sizes.clone();
    let mut app = canvas_app(1.0, move |p| {
        let style = TextStyle::new(10.0);
        s.set([
            p.measure_text(&exact, &style),
            p.measure_text(&longer, &style),
        ]);
        p.text(&longer, (0.0, 0.0), &style, INK);
    });
    app.frame(0).expect("the first frame");
    let [exact, longer] = sizes.get();
    assert!(exact.0 > 0.0);
    assert_eq!(longer, exact, "the chars past the cap are ignored");
}

/// Fix wave (M10): one paint keeps at most `MAX_PAINTER_TEXTS` text layouts. A later `text`
/// call in the same paint draws nothing and a later `measure_text` measures `(0, 0)`; the
/// canvas warns once, not once per paint.
#[test]
fn canvas_keeps_at_most_256_layouts_per_paint() {
    use super::MAX_PAINTER_TEXTS;
    assert_eq!(MAX_PAINTER_TEXTS, 256);
    let sizes: Rc<Cell<[(f32, f32); 2]>> = Rc::default();
    let s = sizes.clone();
    let mut app = canvas_app(1.0, move |p| {
        let style = TextStyle::new(10.0);
        // The last call that keeps a layout measures; every call after it is cut.
        for _ in 0..MAX_PAINTER_TEXTS - 1 {
            p.measure_text("x", &style);
        }
        let last = p.measure_text("Hi", &style);
        p.text("Hi", (0.0, 0.0), &style, INK);
        s.set([last, p.measure_text("Hi", &style)]);
    });
    let glyphs = testing::instances(&app.frame(0).expect("the first frame").scene).glyphs;
    let [last, cut] = sizes.get();
    assert!(last.0 > 0.0, "the 256th call measures");
    assert_eq!(cut, (0.0, 0.0), "a call past the cap measures nothing");
    assert!(glyphs.is_empty(), "nor draws: {glyphs:?}");
    let warnings = app.take_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!((warnings[0].kind, warnings[0].count), ("CanvasTextsCut", 1));
    app.repaint_all();
    app.frame(16_666_667).expect("invalidated");
    assert_eq!(app.take_warnings(), [], "once per canvas");
}

/// The paint walk gives the painter the transform's translation and scale through `Place`. If
/// `Transform` gains a field, this stops compiling: make the walk and `Place` apply it, then
/// update this test.
#[test]
fn a_new_transform_field_needs_the_canvas_place() {
    let Transform {
        dx,
        dy,
        scale,
        pivot,
    } = Transform::translate(5.0, 7.0);
    assert_eq!((dx, dy, scale, pivot), (5.0, 7.0, 1.0, (0.5, 0.5)));
}

/// Fix round 1 (Minor 11): a painter's `Debug` shows its box and scale, nothing drawn.
#[test]
fn a_painter_debugs_without_content() {
    let shown = Rc::new(std::cell::RefCell::new(String::new()));
    let s = shown.clone();
    let mut app = canvas_app(2.0, move |p| {
        p.text("secret", (0.0, 0.0), &TextStyle::new(12.0), INK);
        *s.borrow_mut() = format!("{p:?}");
    });
    app.frame(0).expect("the first frame");
    let shown = shown.borrow();
    assert!(
        shown.starts_with("Painter {") && shown.contains("100.0"),
        "{shown}"
    );
    assert!(!shown.contains("secret"), "{shown}");
}

/// Fix round 1 (Minor 10): a canvas that is not painted keeps its last reads until a change
/// to one of them, which asks for one frame and drops them; later changes ask for nothing.
#[test]
fn a_culled_canvas_asks_for_at_most_one_frame() {
    type Pair = (Signal<f32>, Signal<u32>);
    let signals: Rc<Cell<Option<Pair>>> = Rc::default();
    let out = signals.clone();
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    let mut app = App::new(painter(), move || {
        let shift = signal(0.0_f32);
        let value = signal(0_u32);
        out.set(Some((shift, value)));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            // A clipping box; the canvas inside it moves out with `shift`.
            let holder = cx.element();
            cx.bind_layout(holder, || placed(0.0, 0.0, 100.0, 100.0));
            cx.bind_visual(holder, || Visual::default().clip(true));
            let r = r.clone();
            let c = cx.canvas(placed(0.0, 0.0, 20.0, 20.0), move |p| {
                r.set(r.get() + 1);
                p.fill_rect(
                    PaintRect::new(0.0, 0.0, 1.0 + value.get() as f32, 1.0),
                    [0.0; 4],
                    RED,
                );
            });
            cx.bind_layout(c, move || placed(shift.get(), 0.0, 20.0, 20.0));
            cx.set_children(holder, &[c]);
            cx.set_children(root, &[holder]);
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    let (shift, value) = signals.get().expect("built");
    app.frame(0).expect("the first frame");
    app.update(|| shift.set(500.0));
    app.frame(16).expect("moved out of the clip");
    let painted = runs.get();
    app.update(|| value.set(1));
    assert!(app.frame(32).is_some(), "the first change: one frame");
    assert_eq!(runs.get(), painted, "culled: not painted");
    app.update(|| value.set(2));
    assert!(app.frame(48).is_none(), "later changes ask for nothing");
    // Back in the clip: painted, and its reads collected again.
    app.update(|| shift.set(0.0));
    app.frame(64).expect("moved back");
    assert_eq!(runs.get(), painted + 1);
    app.update(|| value.set(3));
    assert!(app.frame(80).is_some(), "subscribed again");
}

/// Fix round 2 (Minor G): the memo exemption covers only the memo's run scope: a memo whose
/// computation creates a signal, first read inside a paint callback, still panics in debug.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "may only read")]
fn a_memo_that_creates_a_signal_when_first_read_in_a_paint_panics_in_debug_builds() {
    let mut app = app_with(
        || {
            crate::memo(|| {
                let _ = signal(0_u32);
                4.0_f32
            })
        },
        |m, p| p.fill_rect(PaintRect::new(0.0, 0.0, m.get(), 1.0), [0.0; 4], RED),
    );
    let _ = app.frame(0);
}

/// Fix round 2 (Minor F): the room the paint walk, the hit lists and the tickers keep between
/// frames is given back on the memory-pressure and lock path, and the next frame paints the
/// same and grows it again.
#[test]
fn clearing_the_text_caches_releases_the_frame_lists() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            crate::ticker(|_| true).start();
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let kids: Vec<_> = (0..20)
                .map(|i| {
                    let e = cx.element();
                    cx.bind_layout(e, move || placed(i as f32 * 5.0, 0.0, 4.0, 4.0));
                    cx.bind_visual(e, || Visual::default().background(INK));
                    e
                })
                .collect();
            cx.set_children(root, &kids);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let bounds = |s: &Scene| -> Vec<[f32; 4]> { drawn_quads(s).iter().map(|q| q.bounds).collect() };
    let first = bounds(&app.frame(0).expect("the first frame").scene);
    assert_eq!(first.len(), 20);
    // A second frame: the spare hit list has a paint's room too.
    app.frame(16_000_000)
        .expect("the ticker keeps frames coming");
    assert!(app.kept_frame_room() > 0);
    app.clear_text_caches();
    assert_eq!(app.kept_frame_room(), 0, "given back");
    let again = app.frame(32_000_000).expect("a frame is wanted");
    assert_eq!(bounds(&again.scene), first, "painted the same");
    assert!(app.kept_frame_room() > 0, "grown again");
}

/// The time between two frames of the picture tests, in ns.
const FRAME_NS: i64 = 16_666_667;

/// A canvas app (see [`canvas_app`]) at `scale`, with `decoder` installed when given, whose
/// wake hook reports on a channel, and the time of its last frame.
struct PictureApp {
    app: App,
    woke: mpsc::Receiver<()>,
    now: i64,
}

fn picture_app(
    scale: f32,
    decoder: Option<TestDecoder>,
    paint: impl Fn(&mut Painter<'_>) + 'static,
) -> PictureApp {
    let mut app = canvas_app(scale, paint);
    if let Some(decoder) = decoder {
        decoder.install(&mut app);
    }
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.set_wake(Arc::new(move || {
        tx.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(())
            .ok();
    }));
    PictureApp { app, woke, now: 0 }
}

impl PictureApp {
    /// A frame only if the app wants one: its pictures, or `None` when none was drawn.
    fn frame_if_wanted(&mut self) -> Option<Vec<framebind_render::instances::PictureInstance>> {
        self.now += FRAME_NS;
        let frame = self.app.frame(self.now)?;
        let pictures = testing::instances(&frame.scene).pictures;
        self.app.recycle_scene(frame.scene);
        Some(pictures)
    }

    /// A repainted frame's pictures.
    fn frame(&mut self) -> Vec<framebind_render::instances::PictureInstance> {
        self.app.repaint_all();
        self.frame_if_wanted().expect("a repainted frame draws")
    }

    /// Waits for a job's wake, delivers as a host does, then draws only the frames the app
    /// asks for: the pictures of the last one drawn.
    fn arrive(&mut self) -> Vec<framebind_render::instances::PictureInstance> {
        self.woke
            .recv_timeout(WAIT)
            .expect("the job's end wakes the host");
        self.app.deliver_plugin();
        let mut last = Vec::new();
        for _ in 0..4 {
            let Some(pictures) = self.frame_if_wanted() else {
                return last;
            };
            last = pictures;
        }
        panic!("the frames an arrival asks for end");
    }
}

/// Encoded bytes the test decoder reads.
fn encoded() -> Image {
    Image::from_static(b"encoded").expect("within the cap")
}

/// Premultiplied opaque pixels of `width_px` by `height_px`: no decoder needed.
fn pixels(width_px: u32, height_px: u32) -> Image {
    let pixels = vec![200; width_px as usize * height_px as usize * 4];
    Image::from_rgba_opaque(width_px, height_px, pixels).expect("pixels match the sides")
}

#[test]
fn a_canvas_draws_a_shown_picture() {
    let image = pixels(4, 2);
    let mut app = picture_app(2.0, None, move |p| {
        let rect = PaintRect::new(5.0, 5.0, 40.0, 20.0);
        p.image(&image, rect, [4.0, 3.0, 2.0, 1.0], ImageFit::Fill);
    });
    assert!(app.frame().is_empty(), "nothing before its upload");
    let pictures = app.arrive();
    assert_eq!(pictures.len(), 1, "one picture: {pictures:?}");
    let picture = pictures[0];
    // At the canvas's (10, 20) dp plus (5, 5), in px at scale 2.
    assert_eq!(picture.bounds, [30.0, 50.0, 80.0, 40.0]);
    assert_eq!(picture.uv, [0.0, 0.0, 4.0, 2.0], "fill: the whole picture");
    assert_eq!(picture.radii, [8.0, 6.0, 4.0, 2.0], "the radii in px");
    assert_eq!(picture.opacity, 1.0);
}

#[test]
fn a_pending_picture_repaints_its_canvas_on_arrival() {
    let image = encoded();
    let decoder = TestDecoder::sized(32, 32);
    let mut app = picture_app(1.0, Some(decoder), move |p| {
        let rect = PaintRect::new(0.0, 0.0, 64.0, 64.0);
        p.image(&image, rect, [0.0; 4], ImageFit::Fill);
    });
    assert!(app.frame().is_empty(), "nothing while it decodes");
    // The host's route: the wake, a delivery and only the frames the app asks for.
    let pictures = app.arrive();
    assert_eq!(pictures.len(), 1, "the arrival's frame draws it");
    assert_eq!(pictures[0].bounds, [10.0, 20.0, 64.0, 64.0]);
}

#[test]
fn painting_an_image_sets_no_signal() {
    let image = encoded();
    let decoder = TestDecoder::sized(32, 32);
    let mut app = picture_app(1.0, Some(decoder), move |p| {
        let rect = PaintRect::new(0.0, 0.0, 64.0, 64.0);
        p.image(&image, rect, [0.0; 4], ImageFit::Cover);
    });
    // Debug builds refuse a signal made or set in a paint (`read_only`); release builds count.
    app.frame();
    let nodes = app.app.live_reactive_nodes();
    assert_eq!(stats().subscriptions, 0, "loading, it reads no signal");
    assert_eq!(app.arrive().len(), 1);
    app.frame();
    assert_eq!(stats().subscriptions, 0, "shown, it reads no signal");
    assert_eq!(
        app.app.live_reactive_nodes(),
        nodes,
        "no reactive node made"
    );
}

#[test]
fn images_past_the_bound_are_cut_with_one_warning() {
    let image = pixels(2, 2);
    let mut app = picture_app(1.0, None, move |p| {
        for i in 0..=MAX_PAINTER_IMAGES {
            let rect = PaintRect::new(i as f32, 0.0, 8.0, 8.0);
            p.image(&image, rect, [0.0; 4], ImageFit::Fill);
        }
    });
    app.frame();
    let pictures = app.arrive();
    assert_eq!(
        pictures.len(),
        MAX_PAINTER_IMAGES,
        "the call past the bound"
    );
    // The last drawn is the 64th call's, at x = 63 dp from the canvas's 10.
    assert_eq!(pictures[MAX_PAINTER_IMAGES - 1].bounds[0], 73.0);
    let cut = |app: &mut App| {
        app.take_warnings()
            .iter()
            .filter(|w| w.kind == "CanvasImagesCut")
            .map(|w| w.count)
            .sum::<u64>()
    };
    assert_eq!(cut(&mut app.app), 1, "one warning");
    assert_eq!(app.frame().len(), MAX_PAINTER_IMAGES);
    assert_eq!(cut(&mut app.app), 0, "once in the canvas's life");
}

#[test]
fn a_canvas_with_images_at_rest_wants_no_frame() {
    let (gate, entered) = Gate::closed();
    let mut decoder = TestDecoder::sized(32, 32);
    decoder.gate = Some(Arc::clone(&gate));
    let (first, second) = (encoded(), pixels(2, 2));
    let mut app = picture_app(1.0, Some(decoder), move |p| {
        let rect = PaintRect::new(0.0, 0.0, 32.0, 32.0);
        p.image(&first, rect, [0.0; 4], ImageFit::Cover);
        p.image(&second, rect, [0.0; 4], ImageFit::Contain);
    });
    app.frame();
    entered.recv_timeout(WAIT).expect("the decode started");
    // The pixels' copy ends on its own and asks for its frame.
    assert_eq!(app.arrive().len(), 1, "the pixels are shown");
    assert!(app.frame_if_wanted().is_none(), "no frame while it decodes");
    gate.open();
    assert_eq!(app.arrive().len(), 2, "both are shown");
    for _ in 0..3 {
        assert!(app.frame_if_wanted().is_none(), "no frame at rest");
    }
}
