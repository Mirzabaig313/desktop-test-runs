//! Element tree, paint, hit testing and pointer input, checked at the `Scene` level (no GPU).

use crate::testing;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_layout::{Align, Dimension, Edges, LayoutStyle, Offsets, Position};
use framebind_render::color::{Rgba, to_linear_premul};
use framebind_render::scene::{Batch, Kind, Scene};
use framebind_text::{Font, TextPainter, TextStyle};

use crate::{
    App, BackEdge, BackEvent, BuildCx, ElementId, Env, LayoutFrame, PointerEvent, PointerPhase,
    Scope, ShadowStyle, Signal, Transform, View, Visual, create_scope, signal,
};

const FONT: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

const ROOT_BG: Rgba = Rgba(10, 20, 30, 255);
/// A page's background, unlike the clear colour, so it is drawn.
const PAGE: Rgba = Rgba(30, 40, 50, 255);
const CARD: Rgba = Rgba(200, 200, 200, 255);
const EDGE: Rgba = Rgba(50, 60, 70, 255);
const SHADE: Rgba = Rgba(0, 0, 0, 128);
const INK: Rgba = Rgba(255, 255, 255, 255);
const OTHER: Rgba = Rgba(255, 0, 0, 255);

fn font() -> Font {
    Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses")
}

fn painter() -> TextPainter {
    TextPainter::new(font())
}

fn body() -> (TextStyle, Rgba) {
    (TextStyle::new(16.0).with_line_height(1.25), INK)
}

fn sized(w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

/// An absolutely placed box at `(x, y)` dp.
fn placed(x: f32, y: f32, w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        ..sized(w, h)
    }
}

fn filled(c: Rgba) -> Visual {
    Visual {
        background: Some(c),
        ..Visual::default()
    }
}

fn lin(c: Rgba) -> [f32; 4] {
    to_linear_premul(c)
}

fn batch(kind: Kind, s: u32, e: u32) -> Batch {
    Batch { kind, range: s..e }
}

/// A slot to get a value (a signal, a scope) out of the root closure.
fn slot<T: Copy>() -> Rc<Cell<Option<T>>> {
    Rc::new(Cell::new(None))
}

fn take<T: Copy>(s: &Rc<Cell<Option<T>>>) -> T {
    s.get().expect("set while building")
}

fn assert_finite(scene: &Scene) {
    let i = testing::instances(scene);
    for q in &i.quads {
        let v = [q.bounds, q.radii, q.fill, q.border].concat();
        assert!(
            v.iter().chain([&q.border_width]).all(|x| x.is_finite()),
            "{q:?}"
        );
    }
    for s in &i.shadows {
        let v = [s.bounds, s.color].concat();
        assert!(
            v.iter().chain([&s.radius, &s.blur]).all(|x| x.is_finite()),
            "{s:?}"
        );
    }
    for g in &i.glyphs {
        let v = [g.bounds, g.uv, g.color].concat();
        assert!(v.iter().all(|x| x.is_finite()), "{g:?}");
    }
}

// ---- paint ---------------------------------------------------------------------------------

fn card_visual() -> Visual {
    Visual {
        background: Some(CARD),
        radii: [5.0; 4],
        border: Some((2.0, EDGE)),
        shadow: Some(ShadowStyle {
            dy: 3.0,
            blur: 4.0,
            color: SHADE,
        }),
        opacity: 1.0,
        darken: 0.0,
        clip: false,
        focus_ring: None,
        ..Visual::default()
    }
}

/// A root with a background (the clear colour), a page filling it in `PAGE`, and on the page
/// one text card at (10, 20) dp, 100 × 40 dp, padding 4 dp.
fn card_app() -> App {
    App::new(painter(), || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || filled(ROOT_BG));
            let page = cx.element();
            cx.bind_layout(page, || LayoutStyle {
                grow: 1.0,
                ..LayoutStyle::default()
            });
            cx.bind_visual(page, || filled(PAGE));
            let card = cx.text(|| "Hi".to_string(), body);
            cx.bind_layout(card, || LayoutStyle {
                margin: Edges {
                    start: 10.0,
                    top: 20.0,
                    ..Edges::ZERO
                },
                padding: Edges::all(4.0),
                align_self: Some(Align::Start),
                ..sized(100.0, 40.0)
            });
            cx.bind_visual(card, card_visual);
            cx.set_children(page, &[card]);
            cx.set_children(root, &[page]);
            root
        }
    })
}

#[test]
fn paints_background_border_shadow_and_text_in_order() {
    let mut app = card_app();
    app.set_viewport(400, 800, 1.0);
    let frame = app.frame(0).expect("the first frame");
    assert_eq!(frame.clear, ROOT_BG);
    assert!(!frame.wants_next);
    // The root's background is the clear colour with nothing under it, so it is no quad
    // (`Scene::set_clear_color`). The page's quad, then the card's shadow (a new layer, so
    // it draws above the page), its quad and its two glyphs.
    assert_eq!(
        frame.scene.batches(),
        [
            batch(Kind::Quad, 0, 1),
            batch(Kind::Shadow, 0, 1),
            batch(Kind::Quad, 1, 2),
            batch(Kind::Glyph, 0, 2),
        ]
    );
    let i = testing::instances(&frame.scene);
    assert_eq!(i.quads.len(), 2, "the page's quad and the card's");
    assert_eq!(i.quads[0].bounds, [0.0, 0.0, 400.0, 800.0]);
    assert_eq!(i.quads[0].fill, lin(PAGE));
    assert_eq!(i.shadows[0].bounds, [10.0, 23.0, 100.0, 40.0]);
    assert_eq!((i.shadows[0].radius, i.shadows[0].blur), (5.0, 4.0));
    assert_eq!(i.shadows[0].color, lin(SHADE));
    let card = &i.quads[1];
    assert_eq!(card.bounds, [10.0, 20.0, 100.0, 40.0]);
    assert_eq!(card.radii, [5.0; 4]);
    assert_eq!(card.fill, lin(CARD));
    assert_eq!((card.border_width, card.border), (2.0, lin(EDGE)));
    for g in &i.glyphs {
        // Inside the content box (padding 4).
        assert!(
            g.bounds[0] >= 14.0 && g.bounds[0] + g.bounds[2] <= 106.0,
            "{g:?}"
        );
        assert!(
            g.bounds[1] >= 20.0 && g.bounds[1] + g.bounds[3] <= 60.0,
            "{g:?}"
        );
        assert_eq!(g.color, lin(INK));
    }
}

#[test]
fn scale_multiplies_coordinates() {
    let mut one = card_app();
    one.set_viewport(400, 800, 1.0);
    let one = testing::instances(&one.frame(0).expect("frame").scene);
    let mut two = card_app();
    two.set_viewport(800, 1600, 2.0);
    let two = testing::instances(&two.frame(0).expect("frame").scene);

    // The page fills the root at both scales; the root's own background is the clear colour,
    // no quad.
    assert_eq!(two.quads.len(), 2);
    assert_eq!(two.quads[0].bounds, [0.0, 0.0, 800.0, 1600.0]);
    assert_eq!(two.shadows[0].bounds, [20.0, 46.0, 200.0, 80.0]);
    assert_eq!((two.shadows[0].radius, two.shadows[0].blur), (10.0, 8.0));
    assert_eq!(two.quads[1].bounds, [20.0, 40.0, 200.0, 80.0]);
    assert_eq!(two.quads[1].radii, [10.0; 4]);
    assert_eq!(two.quads[1].border_width, 4.0);
    // Text is shaped at the physical size: glyphs twice as tall, inside the scaled padding.
    let tallest = |g: &[framebind_render::instances::GlyphInstance]| {
        g.iter().map(|g| g.bounds[3]).fold(0.0_f32, f32::max)
    };
    let ratio = tallest(&two.glyphs) / tallest(&one.glyphs);
    assert!((1.8..=2.2).contains(&ratio), "{ratio}");
    assert!(two.glyphs.iter().all(|g| g.bounds[0] >= 28.0));
}

#[test]
fn text_is_measured_in_logical_px() {
    let auto_text = || {
        App::new(painter(), || {
            |cx: &mut BuildCx| {
                let root = cx.element();
                let t = cx.text(|| "Network".to_string(), body);
                cx.bind_layout(t, || LayoutStyle {
                    align_self: Some(Align::Start),
                    ..LayoutStyle::default()
                });
                cx.bind_visual(t, || filled(CARD));
                cx.set_children(root, &[t]);
                root
            }
        })
    };
    let mut one = auto_text();
    one.set_viewport(400, 800, 1.0);
    let one = testing::instances(&one.frame(0).expect("frame").scene).quads[0].bounds;
    let mut three = auto_text();
    three.set_viewport(1200, 2400, 3.0);
    let three = testing::instances(&three.frame(0).expect("frame").scene).quads[0].bounds;
    assert!(one[2] > 0.0 && one[3] > 0.0);
    // The same box in dp (shaping at 48 px instead of 16 px moves widths by a pixel or so).
    assert!((three[2] / 3.0 - one[2]).abs() < 1.0, "{one:?} {three:?}");
    assert!((three[3] / 3.0 - one[3]).abs() < 1.0, "{one:?} {three:?}");
}

#[test]
fn font_scale_scales_text_and_relayouts() {
    let label = slot::<ElementId>();
    let seen = slot::<f32>();
    let (l, sn) = (label.clone(), seen.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let t = cx.text(|| "Hello".to_string(), body);
            cx.bind_layout(t, || LayoutStyle {
                align_self: Some(Align::Start),
                ..LayoutStyle::default()
            });
            cx.bind_visual(t, || filled(CARD));
            cx.set_children(root, &[t]);
            let font_scale = cx.env().font_scale;
            crate::effect(move || sn.set(Some(font_scale.get())));
            l.set(Some(t));
            root
        }
    });
    let t = take(&label);
    app.set_viewport(800, 1600, 2.0);
    let one_glyphs = testing::instances(&app.frame(0).expect("frame").scene).glyphs;
    let one = app.layout_of(t).expect("alive");
    assert_eq!(take(&seen), 1.0, "the default font scale");
    assert!(one.w > 0.0 && one.h > 0.0);

    app.set_font_scale(2.0);
    assert_eq!(take(&seen), 2.0);
    let two_glyphs =
        testing::instances(&app.frame(1).expect("a font-scale change relayouts").scene).glyphs;
    let two = app.layout_of(t).expect("alive");
    // The same text at twice the size, in dp (shaping moves widths by a pixel or so).
    assert!((two.w - 2.0 * one.w).abs() < 1.0, "{one:?} {two:?}");
    assert!((two.h - 2.0 * one.h).abs() < 1.0, "{one:?} {two:?}");
    // Painted at the new size too: glyph boxes are about twice as tall, in physical px.
    let tallest = |g: &[framebind_render::instances::GlyphInstance]| {
        g.iter().map(|g| g.bounds[3]).fold(0.0_f32, f32::max)
    };
    assert!(
        (tallest(&two_glyphs) / tallest(&one_glyphs) - 2.0).abs() < 0.2,
        "{} {}",
        tallest(&one_glyphs),
        tallest(&two_glyphs)
    );

    app.set_font_scale(2.0);
    assert!(app.frame(2).is_none(), "the same font scale again");

    // Out of range values are clamped to 0.5..=3, and NaN is 1.
    let size_at = |app: &mut App, fs: f32| {
        app.set_font_scale(fs);
        app.frame(3);
        app.layout_of(t).expect("alive")
    };
    let three = size_at(&mut app, 3.0);
    assert_eq!(size_at(&mut app, 10.0), three);
    assert_eq!(size_at(&mut app, f32::INFINITY), three);
    assert_eq!(take(&seen), 3.0);
    let half = size_at(&mut app, 0.5);
    assert_eq!(size_at(&mut app, 0.1), half);
    assert_eq!(size_at(&mut app, -2.0), half);
    assert_eq!(size_at(&mut app, f32::NAN), one);
    assert_eq!(take(&seen), 1.0);
}

#[test]
fn font_weight_adjustment_draws_text_heavier_and_relayouts() {
    let label = slot::<ElementId>();
    let l = label.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let t = cx.text(|| "Hello".to_string(), body);
            cx.bind_layout(t, || LayoutStyle {
                align_self: Some(Align::Start),
                ..LayoutStyle::default()
            });
            cx.set_children(root, &[t]);
            l.set(Some(t));
            root
        }
    });
    let t = take(&label);
    app.set_viewport(800, 1600, 2.0);
    let glyphs = |app: &mut App, n: i64| app.frame(n).map(|f| testing::instances(&f.scene).glyphs);
    let bounds = |g: &[framebind_render::instances::GlyphInstance]| -> Vec<[f32; 4]> {
        g.iter().map(|g| g.bounds).collect()
    };
    let regular = glyphs(&mut app, 0).expect("frame");
    let size = app.layout_of(t).expect("alive");
    let measured = app.measure_calls();

    // Android's bold text: 400 + 300. The fixture has no weight axis, so its glyphs are drawn
    // emboldened (wider and taller boxes) at the same advances.
    app.set_font_weight_adjustment(300);
    let bold = glyphs(&mut app, 1).expect("a weight change relayouts and repaints");
    assert!(app.measure_calls() > measured, "measured again");
    assert_eq!(
        app.layout_of(t),
        Some(size),
        "a static face keeps its advances"
    );
    assert_eq!(bold.len(), regular.len());
    for (b, r) in bold.iter().zip(&regular) {
        assert!(
            b.bounds[2] > r.bounds[2] && b.bounds[3] > r.bounds[3],
            "{b:?} {r:?}"
        );
    }

    app.set_font_weight_adjustment(300);
    assert!(app.frame(2).is_none(), "the same adjustment again");

    // Extreme adjustments are held to the weights' range, never overflow: the heaviest is
    // emboldened as bold is, the lightest drawn as the face is.
    app.set_font_weight_adjustment(i32::MAX);
    let heaviest = glyphs(&mut app, 3).expect("frame");
    assert_eq!(bounds(&heaviest), bounds(&bold));
    app.set_font_weight_adjustment(i32::MIN);
    let lightest = glyphs(&mut app, 4).expect("frame");
    assert_eq!(bounds(&lightest), bounds(&regular));
    app.set_font_weight_adjustment(0);
    let back = glyphs(&mut app, 5).expect("frame");
    assert_eq!(bounds(&back), bounds(&regular), "back to regular");
}

#[test]
fn visual_change_repaints_without_relayout() {
    let color = slot::<Signal<Rgba>>();
    let c = color.clone();
    let mut app = App::new(painter(), move || {
        let color = signal(CARD);
        c.set(Some(color));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let t = cx.text(|| "Hello world".to_string(), body);
            cx.bind_layout(t, || LayoutStyle {
                align_self: Some(Align::Start),
                ..LayoutStyle::default()
            });
            cx.bind_visual(t, move || filled(color.get()));
            cx.set_children(root, &[t]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let first = testing::instances(&app.frame(0).expect("first frame").scene);
    let measured = app.measure_calls();
    assert!(measured > 0, "the text was measured");
    assert!(app.frame(0).is_none());

    let color = take(&color);
    app.update(|| color.set(OTHER));
    let second = testing::instances(&app.frame(0).expect("a visual change repaints").scene);
    assert_eq!(app.measure_calls(), measured, "no relayout");
    assert_eq!(second.quads[0].fill, lin(OTHER));
    assert_eq!(second.quads[0].bounds, first.quads[0].bounds);
    assert_eq!(second.glyphs.len(), first.glyphs.len());
}

#[test]
fn layout_change_relayouts() {
    let width = slot::<Signal<f32>>();
    let words = slot::<Signal<String>>();
    let (w, t) = (width.clone(), words.clone());
    let mut app = App::new(painter(), move || {
        let width = signal(100.0_f32);
        let words = signal(String::from("a"));
        w.set(Some(width));
        t.set(Some(words));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let bar = cx.element();
            cx.bind_layout(bar, move || sized(width.get(), 30.0));
            cx.bind_visual(bar, || filled(CARD));
            let label = cx.text(move || words.get(), body);
            cx.bind_layout(label, || LayoutStyle {
                align_self: Some(Align::Start),
                ..LayoutStyle::default()
            });
            cx.bind_visual(label, || filled(EDGE));
            cx.set_children(root, &[bar, label]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let first = testing::instances(&app.frame(0).expect("frame").scene);
    assert_eq!(first.quads[0].bounds, [0.0, 0.0, 100.0, 30.0]);
    let label_w = first.quads[1].bounds[2];

    let (width, words) = (take(&width), take(&words));
    app.update(|| width.set(150.0));
    let second = testing::instances(&app.frame(0).expect("a layout change").scene);
    assert_eq!(second.quads[0].bounds, [0.0, 0.0, 150.0, 30.0]);

    let measured = app.measure_calls();
    app.update(|| words.set(String::from("a much longer label")));
    let third = testing::instances(&app.frame(0).expect("a text change").scene);
    assert!(
        app.measure_calls() > measured,
        "the text was measured again"
    );
    assert!(third.quads[1].bounds[2] > label_w);
    assert_eq!(third.quads[1].bounds[1], 30.0, "below the bar");
}

#[test]
fn no_frame_when_nothing_changed() {
    // `buttons` already took the first frame.
    let (mut app, _log) = buttons(1.0);
    assert!(app.frame(0).is_none());
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_none(), "same viewport");
    app.set_system_dark(false);
    assert!(app.frame(0).is_none(), "same theme");
    assert!(!app.pointer(PointerEvent::touch(PointerPhase::Move, 0, 1.0, 1.0, 0)));
    assert!(!app.pointer(PointerEvent::touch(PointerPhase::Up, 0, 1.0, 1.0, 0)));
    assert!(!app.pointer(PointerEvent::cancel(0)));
    // A press on empty space presses nothing.
    assert!(!app.pointer(PointerEvent::touch(PointerPhase::Down, 0, 390.0, 790.0, 0)));
    assert!(app.frame(0).is_none());
    app.set_viewport(401, 800, 1.0);
    assert!(app.frame(0).is_some(), "a new viewport");
}

#[test]
fn dark_toggle_repaints() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let dark = cx.env().dark;
            cx.bind_visual(root, move || {
                filled(if dark.get() { ROOT_BG } else { CARD })
            });
            let t = cx.text(
                || "Theme".to_string(),
                move || (body().0, if dark.get() { INK } else { EDGE }),
            );
            cx.set_children(root, &[t]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let light = app.frame(0).expect("frame");
    assert_eq!(light.clear, CARD);
    let measured = app.measure_calls();

    app.set_system_dark(true);
    let dark = app.frame(0).expect("a theme change repaints");
    assert_eq!(dark.clear, ROOT_BG);
    // The root's new background is the new clear colour, differing from the light one, and
    // not a quad.
    assert_ne!(dark.clear, light.clear);
    let i = testing::instances(&dark.scene);
    assert!(i.quads.is_empty());
    assert!(i.glyphs.iter().all(|g| g.color == lin(INK)));
    assert_eq!(
        app.measure_calls(),
        measured,
        "a color change is not a relayout"
    );

    app.set_system_dark(true);
    assert!(app.frame(0).is_none());
}

#[test]
fn nan_and_zero_viewport_safe() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual {
                background: Some(CARD),
                radii: [f32::NAN, f32::INFINITY, -1.0, 1e30],
                border: Some((f32::NAN, EDGE)),
                shadow: Some(ShadowStyle {
                    dy: f32::NAN,
                    blur: f32::INFINITY,
                    color: SHADE,
                }),
                opacity: f32::NAN,
                darken: f32::NAN,
                clip: false,
                focus_ring: None,
                ..Visual::default()
            });
            let t = cx.text(
                || "Robust".to_string(),
                || {
                    (
                        TextStyle::new(f32::NAN)
                            .with_line_height(f32::INFINITY)
                            .with_max_lines(Some(0)),
                        INK,
                    )
                },
            );
            let b = cx.element();
            cx.bind_layout(b, || LayoutStyle {
                padding: Edges::all(f32::NAN),
                ..sized(f32::INFINITY, -5.0)
            });
            cx.bind_visual(b, || Visual {
                shadow: Some(ShadowStyle {
                    dy: f32::NEG_INFINITY,
                    blur: -1.0,
                    color: SHADE,
                }),
                opacity: 2.0,
                ..filled(EDGE)
            });
            cx.on_tap(b, || {});
            cx.set_children(root, &[t, b]);
            root
        }
    });
    let viewports = [
        (0, 0, 0.0),
        (0, 0, f32::NAN),
        (100, 100, -1.0),
        (u32::MAX, u32::MAX, f32::INFINITY),
        (1080, 2400, 1e30),
        (1, 1, 1e-30),
        (1080, 2400, 2.75),
    ];
    for (w, h, s) in viewports {
        app.set_viewport(w, h, s);
        if let Some(frame) = app.frame(0) {
            assert_finite(&frame.scene);
        }
        for (x, y) in [
            (f32::NAN, 0.0),
            (f32::INFINITY, f32::NEG_INFINITY),
            (5.0, 5.0),
        ] {
            app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
            app.pointer(PointerEvent::touch(PointerPhase::Move, 0, y, x, 0));
            app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, 0));
        }
        app.pointer(PointerEvent::cancel(0));
    }
    app.set_viewport(1080, 2400, 0.0);
    let frame = app.frame(0).expect("the scale changed");
    assert_finite(&frame.scene);
}

#[test]
fn atlas_repack_repaints() {
    // A 256 px atlas that cannot grow: stale filler glyphs plus the app's text do not fit, so
    // the paint evicts the filler and repacks mid-scene (as in the M0 host test).
    let mut painter = TextPainter::with_atlas(font(), 256, 256);
    painter.atlas_mut().begin_frame();
    let filler = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    painter.draw(&mut Scene::default(), filler, (0.0, 100.0), 48.0, INK);
    painter.atlas_mut().begin_frame();

    let color = slot::<Signal<Rgba>>();
    let c = color.clone();
    let mut app = App::new(painter, move || {
        let color = signal(INK);
        c.set(Some(color));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let big = move || (TextStyle::new(48.0).with_line_height(1.2), color.get());
            let t = cx.text(|| "abcdefghijklmnopqrstuvwxyz0123456789".to_string(), big);
            cx.set_children(root, &[t]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let generation = app.text_painter_mut().atlas().generation();
    let first = testing::instances(&app.frame(0).expect("frame").scene);
    let repacked = app.text_painter_mut().atlas().generation();
    assert_ne!(
        repacked, generation,
        "precondition: the atlas repacked during the paint"
    );

    // Repaint with every glyph cached: these uvs are the atlas entries after the repack.
    let color = take(&color);
    app.update(|| color.set(OTHER));
    let second = testing::instances(&app.frame(0).expect("frame").scene);
    assert_eq!(app.text_painter_mut().atlas().generation(), repacked);
    let uvs = |i: &framebind_render::testing::InstanceData| -> Vec<[f32; 4]> {
        i.glyphs.iter().map(|g| g.uv).collect()
    };
    assert!(!first.glyphs.is_empty());
    assert_eq!(uvs(&first), uvs(&second), "the first frame used stale uvs");
}

// ---- input ---------------------------------------------------------------------------------

pub(crate) type Log = Rc<RefCell<Vec<String>>>;

fn logging(cx: &mut BuildCx, e: ElementId, name: &'static str, log: &Log) {
    let l = log.clone();
    cx.on_press_change(e, move |down| {
        l.borrow_mut().push(format!("{name} press {down}"))
    });
    let l = log.clone();
    cx.on_tap(e, move || l.borrow_mut().push(format!("{name} tap")));
}

/// Button `a` at (100, 100) dp and button `b` at (100, 300) dp, both 100 × 50 dp, in a
/// 400 × 800 dp viewport.
fn buttons(scale: f32) -> (App, Log) {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let a = cx.element();
            cx.bind_layout(a, || placed(100.0, 100.0, 100.0, 50.0));
            cx.bind_visual(a, || filled(CARD));
            logging(cx, a, "a", &l);
            let b = cx.element();
            cx.bind_layout(b, || placed(100.0, 300.0, 100.0, 50.0));
            cx.bind_visual(b, || filled(EDGE));
            logging(cx, b, "b", &l);
            cx.set_children(root, &[a, b]);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    assert!(app.frame(0).is_some());
    (app, log)
}

fn down(id: u32, x: f32, y: f32) -> PointerEvent {
    PointerEvent::touch(PointerPhase::Down, id, x, y, 0)
}
fn mv(id: u32, x: f32, y: f32) -> PointerEvent {
    PointerEvent::touch(PointerPhase::Move, id, x, y, 0)
}
fn up(id: u32, x: f32, y: f32) -> PointerEvent {
    PointerEvent::touch(PointerPhase::Up, id, x, y, 0)
}

pub(crate) fn entries(log: &Log) -> Vec<String> {
    log.borrow().clone()
}

fn note(log: &Log, s: &str) {
    log.borrow_mut().push(s.to_owned());
}

pub(crate) const FRAME_NS: i64 = 16_666_667;

/// A scene with `n` quads in it.
fn quads(n: usize) -> framebind_render::scene::Scene {
    let mut scene = framebind_render::scene::Scene::default();
    for i in 0..n {
        scene.push_quad(framebind_render::scene::Quad {
            bounds: framebind_render::geometry::Rect {
                x: i as f32,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            radii: [0.0; 4],
            fill: CARD,
            border_width: 0.0,
            border: CARD,
        });
    }
    scene
}

/// An app whose root holds one `w` × `w` dp child: returns the app and the child.
fn one_child(w: f32) -> (App, ElementId) {
    let made = slot::<ElementId>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let child = cx.element();
            cx.bind_layout(child, move || sized(w, w));
            cx.set_children(root, &[child]);
            m.set(Some(child));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    (app, take(&made))
}

#[test]
fn tap_fires_on_up_within_slop() {
    let (mut app, log) = buttons(1.0);
    // The press changes nothing drawn, and a resting finger wants no frames.
    assert!(!app.pointer(down(0, 150.0, 125.0)));
    assert_eq!(entries(&log), ["a press true"]);
    assert!(app.frame(0).is_none());
    assert!(app.pointer(mv(0, 155.0, 130.0)), "7 px is within 8 dp");
    assert!(!app.pointer(up(0, 155.0, 130.0)));
    assert_eq!(entries(&log), ["a press true", "a press false", "a tap"]);
    assert!(app.frame(0).is_none());

    // At 2.75 px/dp the slop is 22 px.
    let (mut app, log) = buttons(2.75);
    app.pointer(down(0, 412.0, 343.0));
    app.pointer(mv(0, 432.0, 343.0));
    app.pointer(up(0, 432.0, 343.0));
    assert_eq!(entries(&log), ["a press true", "a press false", "a tap"]);
}

#[test]
fn move_beyond_slop_cancels() {
    let (mut app, log) = buttons(1.0);
    app.pointer(down(0, 150.0, 125.0));
    assert!(
        !app.pointer(mv(0, 159.0, 125.0)),
        "released: no frames wanted"
    );
    assert_eq!(entries(&log), ["a press true", "a press false"]);
    // Coming back inside the slop does not press again, and lifting does not tap.
    app.pointer(mv(0, 150.0, 125.0));
    app.pointer(up(0, 150.0, 125.0));
    assert_eq!(entries(&log), ["a press true", "a press false"]);

    // An `Up` beyond the slop with no `Move` before it does not tap either.
    let (mut app, log) = buttons(2.0);
    app.pointer(down(0, 300.0, 250.0));
    app.pointer(up(0, 317.0, 250.0));
    assert_eq!(entries(&log), ["a press true", "a press false"]);
}

#[test]
fn cancel_and_out_of_order_events_never_tap() {
    let (mut app, log) = buttons(1.0);
    // Up and Move without Down, Cancel with nothing down.
    app.pointer(up(0, 150.0, 125.0));
    app.pointer(mv(0, 150.0, 125.0));
    app.pointer(PointerEvent::cancel(0));
    assert!(entries(&log).is_empty());

    // Down, Cancel, then Move and Up after the Cancel.
    app.pointer(down(0, 150.0, 125.0));
    app.pointer(PointerEvent::cancel(0));
    app.pointer(mv(0, 150.0, 125.0));
    app.pointer(up(0, 150.0, 125.0));
    assert_eq!(entries(&log), ["a press true", "a press false"]);
    log.borrow_mut().clear();

    // A Down at NaN presses nothing; an Up at NaN releases without a tap.
    app.pointer(down(0, f32::NAN, 125.0));
    app.pointer(up(0, 150.0, 125.0));
    assert!(entries(&log).is_empty());
    app.pointer(down(0, 150.0, 125.0));
    app.pointer(up(0, f32::NAN, f32::INFINITY));
    assert_eq!(entries(&log), ["a press true", "a press false"]);
    log.borrow_mut().clear();

    // An Up for another pointer id is not this press's Up.
    app.pointer(down(0, 150.0, 125.0));
    app.pointer(up(3, 150.0, 125.0));
    app.pointer(PointerEvent::cancel(0));
    assert_eq!(entries(&log), ["a press true", "a press false"]);
}

#[test]
fn lost_up_does_not_block_input() {
    let (mut app, log) = buttons(1.0);
    app.pointer(down(0, 150.0, 125.0));
    // The Up was lost: the next gesture's Down releases the old press without a tap.
    app.pointer(down(0, 150.0, 325.0));
    app.pointer(up(0, 150.0, 325.0));
    assert_eq!(
        entries(&log),
        [
            "a press true",
            "a press false",
            "b press true",
            "b press false",
            "b tap"
        ]
    );
}

#[test]
fn second_pointer_ignored() {
    let (mut app, log) = buttons(1.0);
    app.pointer(down(0, 150.0, 125.0));
    app.pointer(down(1, 150.0, 325.0));
    app.pointer(mv(1, 390.0, 790.0));
    app.pointer(up(1, 150.0, 325.0));
    assert_eq!(entries(&log), ["a press true"]);
    app.pointer(up(0, 150.0, 125.0));
    assert_eq!(entries(&log), ["a press true", "a press false", "a tap"]);
}

#[test]
fn tap_on_element_removed_during_press_is_dropped() {
    let log: Log = Rc::default();
    let token = Rc::new(());
    let scope = slot::<Scope>();
    let (l, t, s) = (log.clone(), token.clone(), scope.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || filled(ROOT_BG));
            let child = create_scope(None);
            s.set(Some(child));
            let button = child.run(|| {
                let b = cx.element();
                cx.bind_layout(b, || placed(100.0, 100.0, 100.0, 50.0));
                cx.bind_visual(b, || filled(CARD));
                logging(cx, b, "a", &l);
                cx.on_tap(b, {
                    let (l, t) = (l.clone(), t.clone());
                    move || {
                        let _keep = &t;
                        l.borrow_mut().push("a tap".into());
                    }
                });
                b
            });
            cx.set_children(root, &[button]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let first = app.frame(0).expect("frame");
    // The button; the root's background is the clear colour, not a quad.
    assert_eq!(testing::instances(&first.scene).quads.len(), 1);
    let nodes = app.layout_nodes();
    assert_eq!(Rc::strong_count(&token), 2);

    app.pointer(down(0, 150.0, 125.0));
    assert_eq!(entries(&log), ["a press true"]);
    let child = take(&scope);
    app.update(|| child.dispose());
    assert_eq!(
        app.layout_nodes(),
        nodes - 1,
        "the layout node went with the element"
    );
    assert_eq!(Rc::strong_count(&token), 1, "the handlers were dropped");

    // The press ended silently: no frames wanted for it, then no release and no tap.
    let frame = app.frame(0).expect("the removal repaints");
    assert!(!frame.wants_next, "the press ended with its element");
    assert_eq!(
        testing::instances(&frame.scene).quads.len(),
        0,
        "the button is painted no more"
    );
    assert!(!app.pointer(up(0, 150.0, 125.0)));
    assert_eq!(entries(&log), ["a press true"]);
    assert!(app.frame(0).is_none());
    // Nothing is hit where the button was.
    assert!(!app.pointer(down(0, 150.0, 125.0)));
    app.pointer(up(0, 150.0, 125.0));
    assert_eq!(entries(&log), ["a press true"]);
}

#[test]
fn element_removed_by_its_own_press_handler_does_not_tap() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let child = create_scope(None);
            let button = child.run(|| {
                let b = cx.element();
                cx.bind_layout(b, || placed(0.0, 0.0, 100.0, 100.0));
                let l2 = l.clone();
                cx.on_press_change(b, move |down| {
                    l2.borrow_mut().push(format!("press {down}"));
                    child.dispose();
                });
                cx.on_tap(b, move || l.borrow_mut().push("tap".into()));
                b
            });
            cx.set_children(root, &[button]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    app.pointer(down(0, 50.0, 50.0));
    app.pointer(up(0, 50.0, 50.0));
    assert_eq!(entries(&log), ["press true"]);
}

#[test]
fn topmost_handler_wins() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let a = cx.element();
            cx.bind_layout(a, || placed(0.0, 0.0, 200.0, 200.0));
            logging(cx, a, "a", &l);
            let d = cx.element();
            cx.bind_layout(d, || placed(0.0, 0.0, 50.0, 50.0));
            logging(cx, d, "d", &l);
            cx.set_children(a, &[d]);
            let b = cx.element();
            cx.bind_layout(b, || placed(100.0, 100.0, 200.0, 200.0));
            logging(cx, b, "b", &l);
            // Painted last, without handlers: where it covers `a` and `b`, it takes the press
            // and nothing is pressed.
            let c = cx.element();
            cx.bind_layout(c, || placed(150.0, 150.0, 200.0, 200.0));
            cx.bind_visual(c, || filled(CARD));
            cx.set_children(root, &[a, b, c]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let tap = |app: &mut App, x: f32, y: f32| {
        app.pointer(down(0, x, y));
        app.pointer(up(0, x, y));
    };
    tap(&mut app, 120.0, 120.0);
    tap(&mut app, 175.0, 175.0);
    tap(&mut app, 25.0, 25.0);
    tap(&mut app, 75.0, 75.0);
    tap(&mut app, 390.0, 790.0);
    assert_eq!(
        entries(&log),
        [
            "b press true",
            "b press false",
            "b tap",
            "d press true",
            "d press false",
            "d tap",
            "a press true",
            "a press false",
            "a tap",
        ]
    );
}

#[test]
fn overlay_without_handler_blocks_button_below() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let button = cx.element();
            cx.bind_layout(button, || placed(100.0, 100.0, 100.0, 50.0));
            logging(cx, button, "button", &l);
            // A scrim over the top half of the button, with no handlers of its own.
            let scrim = cx.element();
            cx.bind_layout(scrim, || placed(0.0, 0.0, 400.0, 125.0));
            cx.bind_visual(scrim, || filled(SHADE));
            cx.set_children(root, &[button, scrim]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    assert!(
        !app.pointer(down(0, 150.0, 110.0)),
        "the scrim takes the press"
    );
    app.pointer(up(0, 150.0, 110.0));
    assert!(entries(&log).is_empty());
    // The half the scrim leaves uncovered still works.
    app.pointer(down(0, 150.0, 140.0));
    app.pointer(up(0, 150.0, 140.0));
    assert_eq!(
        entries(&log),
        ["button press true", "button press false", "button tap"]
    );
}

#[test]
fn tap_on_button_label_bubbles_to_button() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let button = cx.element();
            cx.bind_layout(button, || placed(100.0, 100.0, 200.0, 60.0));
            logging(cx, button, "button", &l);
            // Label inside a box inside the button: neither has handlers.
            let inner = cx.element();
            cx.bind_layout(inner, || LayoutStyle {
                padding: Edges::all(4.0),
                ..sized(150.0, 50.0)
            });
            let label = cx.text(|| "Save".to_string(), body);
            cx.set_children(inner, &[label]);
            cx.set_children(button, &[inner]);
            cx.set_children(root, &[button]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    app.pointer(down(0, 110.0, 110.0));
    app.pointer(up(0, 110.0, 110.0));
    assert_eq!(
        entries(&log),
        ["button press true", "button press false", "button tap"]
    );
}

#[test]
fn frame_time_follows_the_host_clock() {
    let mut app = card_app();
    app.set_viewport(400, 800, 1.0);
    app.frame(5_000).expect("frame");
    assert_eq!(app.now_ns(), 5_000);
    assert!(app.frame(2_000).is_none());
    // A clock that went back is the new base (keeping the old maximum would freeze animations).
    assert_eq!(app.now_ns(), 2_000);
    app.frame(7_000);
    assert_eq!(app.now_ns(), 7_000);
}

#[test]
fn handler_state_changes_apply_before_the_next_frame() {
    let pressed = slot::<Signal<bool>>();
    let p = pressed.clone();
    let mut app = App::new(painter(), move || {
        let pressed = signal(false);
        p.set(Some(pressed));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let b = cx.element();
            cx.bind_layout(b, || placed(0.0, 0.0, 100.0, 100.0));
            cx.bind_visual(b, move || filled(if pressed.get() { OTHER } else { CARD }));
            cx.on_press_change(b, move |down| pressed.set(down));
            cx.set_children(root, &[b]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert_eq!(
        testing::instances(&app.frame(0).expect("frame").scene).quads[0].fill,
        lin(CARD)
    );
    assert!(app.pointer(down(0, 50.0, 50.0)));
    let frame = app.frame(0).expect("pressed");
    assert_eq!(testing::instances(&frame.scene).quads[0].fill, lin(OTHER));
    assert!(!frame.wants_next, "drawn; the resting finger wants no more");
    assert!(app.pointer(up(0, 50.0, 50.0)), "the release repaints");
    let frame = app.frame(0).expect("released");
    assert_eq!(testing::instances(&frame.scene).quads[0].fill, lin(CARD));
    assert!(!frame.wants_next);
}

#[test]
fn opacity_fades_the_subtree() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual {
                opacity: 0.5,
                ..filled(Rgba(0, 0, 0, 200))
            });
            let child = cx.element();
            cx.bind_layout(child, || sized(10.0, 10.0));
            cx.bind_visual(child, || filled(Rgba(0, 0, 0, 255)));
            cx.set_children(root, &[child]);
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    let i = testing::instances(&app.frame(0).expect("frame").scene);
    assert_eq!(i.quads[0].fill, lin(Rgba(0, 0, 0, 100)));
    assert_eq!(i.quads[1].fill, lin(Rgba(0, 0, 0, 128)));
}

#[test]
fn later_siblings_paint_above_earlier_text() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let label = cx.text(|| "Under".to_string(), body);
            let badge = cx.element();
            cx.bind_layout(badge, || placed(0.0, 0.0, 10.0, 10.0));
            cx.bind_visual(badge, || filled(OTHER));
            cx.set_children(root, &[label, badge]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let frame = app.frame(0).expect("frame");
    let glyphs = testing::instances(&frame.scene).glyphs.len() as u32;
    assert!(glyphs > 0);
    // The badge's quad comes after the label's glyphs, so it starts a new layer.
    assert_eq!(
        frame.scene.batches(),
        [batch(Kind::Glyph, 0, glyphs), batch(Kind::Quad, 0, 1)]
    );
}

#[test]
fn separate_text_cards_share_one_layer() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let first = cx.text(|| "One".to_string(), body);
            cx.bind_layout(first, || placed(10.0, 10.0, 100.0, 40.0));
            cx.bind_visual(first, || filled(CARD));
            let second = cx.text(|| "Two".to_string(), body);
            cx.bind_layout(second, || placed(10.0, 100.0, 100.0, 40.0));
            cx.bind_visual(second, || filled(CARD));
            cx.set_children(root, &[first, second]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let frame = app.frame(0).expect("frame");
    let glyphs = testing::instances(&frame.scene).glyphs.len() as u32;
    assert!(glyphs > 0);
    // The second card's quad follows the first card's text but doesn't overlap it, so both
    // cards draw as one quad batch and one glyph batch instead of a layer each.
    assert_eq!(
        frame.scene.batches(),
        [batch(Kind::Quad, 0, 2), batch(Kind::Glyph, 0, glyphs)]
    );
}

#[test]
fn element_built_under_a_disposed_owner_is_removed_at_once() {
    let late = slot::<ElementId>();
    let l = late.clone();
    let app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let dying = create_scope(None);
            let e = dying.run(|| {
                dying.dispose();
                let e = cx.element();
                // Bindings and handlers on the dead element are dropped too.
                cx.bind_visual(e, || filled(CARD));
                cx.on_tap(e, || {});
                e
            });
            l.set(Some(e));
            cx.set_children(root, &[e]);
            root
        }
    });
    assert_eq!(app.layout_nodes(), 1, "only the root's node is left");
    let _ = take(&late);
}

#[test]
fn panicking_handler_is_kept_and_the_app_stays_usable() {
    let taps = Rc::new(Cell::new(0));
    let t = taps.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let b = cx.element();
            cx.bind_layout(b, || placed(0.0, 0.0, 100.0, 100.0));
            cx.on_tap(b, move || {
                t.set(t.get() + 1);
                assert!(t.get() > 1, "first tap fails");
            });
            cx.set_children(root, &[b]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    app.pointer(down(0, 50.0, 50.0));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.pointer(up(0, 50.0, 50.0));
    }));
    assert!(result.is_err(), "the handler's panic propagates");
    app.pointer(down(0, 50.0, 50.0));
    app.pointer(up(0, 50.0, 50.0));
    assert_eq!(taps.get(), 2, "the handler was kept");
    assert!(app.frame(0).is_none());
}

// ---- fix round 1 ---------------------------------------------------------------------------

#[test]
fn dark_toggle_updates_the_default_clear_color() {
    // Nothing reads `dark` and the root has no background: only the default clear changes.
    let mut app = App::new(painter(), || |cx: &mut BuildCx| cx.element());
    app.set_viewport(100, 100, 1.0);
    assert_eq!(app.frame(0).expect("frame").clear, Rgba(255, 255, 255, 255));
    app.set_system_dark(true);
    let frame = app.frame(0).expect("the default clear color changed");
    assert_eq!(frame.clear, Rgba(0, 0, 0, 255));
    app.set_system_dark(true);
    assert!(app.frame(0).is_none());
}

#[test]
fn zero_size_text_paints_nothing() {
    for style in [sized(0.0, 20.0), sized(100.0, 0.0)] {
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                let t = cx.text(|| "Hidden".to_string(), body);
                cx.bind_layout(t, move || LayoutStyle {
                    align_self: Some(Align::Start),
                    ..style
                });
                cx.set_children(root, &[t]);
                root
            }
        });
        app.set_viewport(400, 800, 1.0);
        let glyphs = testing::instances(&app.frame(0).expect("frame").scene)
            .glyphs
            .len();
        assert_eq!(glyphs, 0, "{style:?}");
    }
    // Padding that eats the whole box counts too.
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let t = cx.text(|| "Hidden".to_string(), body);
            cx.bind_layout(t, || LayoutStyle {
                align_self: Some(Align::Start),
                padding: Edges::all(10.0),
                ..sized(20.0, 40.0)
            });
            cx.set_children(root, &[t]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(
        testing::instances(&app.frame(0).expect("frame").scene)
            .glyphs
            .is_empty()
    );
}

#[test]
fn disposing_the_view_scope_leaves_the_app_usable() {
    // The root builder disposes its own scope: the view is gone, the env is not.
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            Scope::current().expect("the view scope").dispose();
            cx.element()
        }
    });
    app.set_system_dark(true);
    app.set_viewport(100, 100, 2.0);
    let frame = app.frame(0).expect("frame");
    assert!(testing::instances(&frame.scene).quads.is_empty());
    assert_eq!(frame.clear, Rgba(0, 0, 0, 255));

    // A handler disposes the view scope it captured while building.
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let view = Scope::current().expect("the view scope");
            let root = cx.element();
            cx.bind_visual(root, || filled(CARD));
            cx.on_tap(root, move || view.dispose());
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    app.frame(0).expect("frame");
    app.pointer(down(0, 50.0, 50.0));
    app.pointer(up(0, 50.0, 50.0));
    app.set_system_dark(true);
    app.set_viewport(200, 200, 1.0);
    let frame = app.frame(0).expect("the view was removed");
    assert!(testing::instances(&frame.scene).quads.is_empty());
    assert!(!app.pointer(down(0, 50.0, 50.0)));
}

// ---- dynamic subtrees and layout signals ---------------------------------------------------

/// A row `h` dp tall, filled so it paints.
fn row(cx: &mut BuildCx, h: f32) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || LayoutStyle {
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    });
    cx.bind_visual(e, || filled(CARD));
    e
}

#[test]
fn bind_children_rebuild_and_dispose_old() {
    type Built = Rc<RefCell<Vec<(ElementId, Signal<u32>)>>>;
    let count = slot::<Signal<usize>>();
    let built: Built = Rc::new(RefCell::new(Vec::new()));
    let cleanups = Rc::new(Cell::new(0));
    let (c, b, cl) = (count.clone(), built.clone(), cleanups.clone());
    let mut app = App::new(painter(), move || {
        let count = signal(2_usize);
        c.set(Some(count));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_children(root, move |cx| {
                (0..count.get())
                    .map(|_| {
                        let e = row(cx, 10.0);
                        b.borrow_mut().push((e, signal(7)));
                        let cl = cl.clone();
                        crate::on_cleanup(move || cl.set(cl.get() + 1));
                        e
                    })
                    .collect()
            });
            // A tap on the root grows the list: handlers may create subtrees.
            cx.on_tap(root, move || count.update(|n| *n += 1));
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    let first = testing::instances(&app.frame(0).expect("frame").scene);
    assert_eq!(first.quads.len(), 2);
    assert_eq!(app.layout_nodes(), 3);
    let old: Vec<(ElementId, Signal<u32>)> = built.borrow().clone();
    assert_eq!(app.layout_of(old[1].0).map(|f| f.y), Some(10.0));

    let count = take(&count);
    app.update(|| count.set(4));
    assert_eq!(cleanups.get(), 2, "the old run's cleanups ran");
    for (e, s) in &old {
        assert_eq!(app.layout_of(*e), None, "old elements are removed");
        assert!(!app.update(|| s.is_alive()), "old signals are disposed");
    }
    assert_eq!(app.layout_nodes(), 5, "old layout nodes are freed");
    let second = testing::instances(&app.frame(0).expect("rebuilt").scene);
    assert_eq!(second.quads.len(), 4);
    assert_eq!(second.quads[3].bounds, [0.0, 30.0, 100.0, 10.0]);

    app.pointer(down(0, 50.0, 95.0));
    app.pointer(up(0, 50.0, 95.0));
    assert_eq!(app.layout_nodes(), 6, "a handler grew the list");
    app.update(|| count.set(0));
    assert_eq!(app.layout_nodes(), 1);
    let empty = testing::instances(&app.frame(0).expect("emptied").scene);
    assert!(empty.quads.is_empty());
}

#[test]
fn bind_keyed_children_keep_surviving_scopes() {
    type PerKey = Rc<RefCell<Vec<(u32, ElementId, Signal<u32>)>>>;
    let keys = slot::<Signal<Vec<u32>>>();
    let per_key: PerKey = Rc::new(RefCell::new(Vec::new()));
    let (k, p) = (keys.clone(), per_key.clone());
    let mut app = App::new(painter(), move || {
        let keys = signal(vec![1_u32, 2, 3]);
        k.set(Some(keys));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_keyed_children(
                root,
                move || keys.get(),
                move |cx, &key| {
                    let e = row(cx, 10.0);
                    p.borrow_mut().push((key, e, signal(key)));
                    e
                },
            );
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    app.frame(0).expect("frame");
    assert_eq!(app.layout_nodes(), 4);
    let first: Vec<_> = per_key.borrow().clone();
    let (_, two, two_state) = first[1];
    app.update(|| two_state.set(42));

    let keys = take(&keys);
    app.update(|| keys.set(vec![2, 3, 4]));
    let after: Vec<_> = per_key.borrow().clone();
    assert_eq!(after.len(), 4, "only key 4 was built");
    assert_eq!(after[3].0, 4);
    assert_eq!(app.layout_of(first[0].1), None, "key 1 is gone");
    assert!(!app.update(|| first[0].2.is_alive()));
    assert_eq!(app.update(|| two_state.get()), 42, "key 2 kept its state");
    assert_eq!(app.layout_nodes(), 4);
    app.frame(0).expect("frame");
    assert_eq!(app.layout_of(two).map(|f| f.y), Some(0.0));
    assert_eq!(app.layout_of(after[3].1).map(|f| f.y), Some(20.0));

    // Duplicate keys: the first occurrence wins, the others are ignored.
    app.update(|| keys.set(vec![3, 3, 2, 3]));
    assert_eq!(per_key.borrow().len(), 4, "nothing new was built");
    assert_eq!(app.layout_nodes(), 3);
    app.frame(0).expect("frame");
    assert_eq!(app.layout_of(first[2].1).map(|f| f.y), Some(0.0));
    assert_eq!(app.layout_of(two).map(|f| f.y), Some(10.0));

    app.update(|| keys.set(Vec::new()));
    assert_eq!(app.layout_nodes(), 1);
    assert!(!app.update(|| two_state.is_alive()));
}

#[test]
fn keyed_reorder_moves_without_rebuild() {
    let keys = slot::<Signal<Vec<&'static str>>>();
    let builds = Rc::new(RefCell::new(Vec::new()));
    let (k, b) = (keys.clone(), builds.clone());
    let mut app = App::new(painter(), move || {
        let keys = signal(vec!["a", "b", "c"]);
        k.set(Some(keys));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_keyed_children(
                root,
                move || keys.get(),
                move |cx, key| {
                    let e = row(cx, 10.0);
                    b.borrow_mut().push((*key, e));
                    e
                },
            );
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    app.frame(0).expect("frame");
    let built: Vec<_> = builds.borrow().clone();
    let keys = take(&keys);
    app.update(|| keys.set(vec!["c", "a", "b"]));
    assert_eq!(builds.borrow().len(), 3, "nothing was rebuilt");
    app.frame(0).expect("reordered");
    let y = |i: usize| app.layout_of(built[i].1).map(|f| f.y);
    assert_eq!((y(2), y(0), y(1)), (Some(0.0), Some(10.0), Some(20.0)));
    assert_eq!(app.layout_nodes(), 4);
}

#[test]
fn frame_signal_updates_after_layout() {
    let width = slot::<Signal<f32>>();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (w, s) = (width.clone(), seen.clone());
    let mut app = App::new(painter(), move || {
        let width = signal(40.0_f32);
        w.set(Some(width));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let bar = cx.element();
            cx.bind_layout(bar, move || LayoutStyle {
                align_self: Some(Align::Start),
                ..sized(width.get(), 10.0)
            });
            let frame = cx.frame_signal(bar);
            let again = cx.frame_signal(bar);
            assert_eq!(
                format!("{again:?}"),
                format!("{frame:?}"),
                "one per element"
            );
            crate::effect(move || s.borrow_mut().push(frame.get()));
            cx.set_children(root, &[bar]);
            root
        }
    });
    let at = |w: f32| LayoutFrame {
        x: 0.0,
        y: 0.0,
        w,
        h: 10.0,
    };
    assert_eq!(
        *seen.borrow(),
        vec![LayoutFrame::default()],
        "before layout"
    );
    app.set_viewport(100, 100, 1.0);
    app.frame(0).expect("frame");
    assert_eq!(*seen.borrow(), vec![LayoutFrame::default(), at(40.0)]);

    let width = take(&width);
    app.update(|| width.set(60.0));
    app.frame(0).expect("relayout");
    assert_eq!(seen.borrow().last(), Some(&at(60.0)));
    assert_eq!(seen.borrow().len(), 3);

    // A relayout that moves nothing writes nothing, and a change below the epsilon neither.
    app.set_viewport(100, 120, 1.0);
    app.frame(0).expect("relayout");
    app.update(|| width.set(60.000_01));
    app.frame(0).expect("relayout");
    assert_eq!(seen.borrow().len(), 3);
}

#[test]
fn layout_feedback_is_bounded() {
    let runs = Rc::new(Cell::new(0));
    let bar_slot = slot::<ElementId>();
    let (r, b) = (runs.clone(), bar_slot.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let bar = cx.element();
            b.set(Some(bar));
            let frame = cx.frame_signal(bar);
            // Always 10 dp wider than its last layout: never settles.
            cx.bind_layout(bar, move || {
                r.set(r.get() + 1);
                LayoutStyle {
                    align_self: Some(Align::Start),
                    ..sized(frame.get().w + 10.0, 10.0)
                }
            });
            cx.set_children(root, &[bar]);
            root
        }
    });
    app.set_viewport(1000, 100, 1.0);
    assert_eq!(runs.get(), 1);
    let frame = app.frame(0).expect("frame");
    assert!(frame.effects_capped, "the feedback loop was cut");
    assert_eq!(runs.get(), 4, "three publish rounds");
    let bar = take(&bar_slot);
    assert_eq!(app.layout_of(bar).map(|f| f.w), Some(40.0));
    // A cut layout asks for the next frame, which goes on with three rounds more, so that one
    // which only needs time settles. This one never does: it stops after 8 such frames.
    assert!(frame.wants_next, "the next frame goes on");
    for k in 1..=8 {
        let frame = app.frame(0).expect("a continued frame");
        assert!(frame.effects_capped, "continued frame {k}");
        assert_eq!(runs.get(), 4 + 3 * k, "three publish rounds in frame {k}");
        assert_eq!(frame.wants_next, k < 8, "continued frame {k}");
    }
    assert_eq!(app.layout_of(bar).map(|f| f.w), Some(280.0));
    assert!(app.frame(0).is_none(), "and it stops there");

    // A binding that settles is not capped.
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let bar = cx.element();
            let frame = cx.frame_signal(bar);
            cx.bind_layout(bar, move || LayoutStyle {
                align_self: Some(Align::Start),
                ..sized((frame.get().w + 10.0).min(30.0), 10.0)
            });
            cx.set_children(root, &[bar]);
            root
        }
    });
    app.set_viewport(1000, 100, 1.0);
    let frame = app.frame(0).expect("frame");
    assert!(!frame.effects_capped);
    assert!(app.frame(0).is_none());
}

#[test]
fn set_children_large_is_linear() {
    const K: usize = 10_000;
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let other = cx.element();
            let kids: Vec<ElementId> = (0..K).map(|_| cx.element()).collect();
            cx.set_children(root, &kids);
            let reversed: Vec<ElementId> = kids.iter().rev().copied().collect();
            cx.set_children(root, &reversed);
            let mut half = kids[..K / 2].to_vec();
            half.extend_from_slice(&kids[..K / 2]);
            half.push(other);
            cx.set_children(other, &half);
            cx.set_children(root, &[other]);
            root
        }
    });
    let input = 3 * K + K / 2 + 2;
    let ops = app.set_children_ops();
    assert!(ops <= 8 * input, "{ops} ops for {input} children");
    assert_eq!(app.layout_nodes(), K + 2);
    app.set_viewport(100, 100, 1.0);
    app.frame(0).expect("frame");
}

#[test]
fn repaint_all_repaints_everything() {
    let mut app = card_app();
    app.set_viewport(400, 800, 2.0);
    let first = testing::instances(&app.frame(0).expect("frame").scene);
    let measured = app.measure_calls();
    assert!(app.frame(0).is_none());
    app.repaint_all();
    let again = testing::instances(&app.frame(0).expect("an invalidated app repaints").scene);
    let quads = |i: &framebind_render::testing::InstanceData| {
        i.quads
            .iter()
            .map(|q| (q.bounds, q.fill))
            .collect::<Vec<_>>()
    };
    let glyphs = |i: &framebind_render::testing::InstanceData| {
        i.glyphs.iter().map(|g| g.bounds).collect::<Vec<_>>()
    };
    assert!(!first.quads.is_empty() && !first.glyphs.is_empty());
    assert_eq!(quads(&again), quads(&first), "the whole scene, unchanged");
    assert_eq!(glyphs(&again), glyphs(&first));
    assert_eq!(again.shadows.len(), first.shadows.len());
    assert_eq!(app.measure_calls(), measured, "no relayout");
    assert!(app.frame(0).is_none());
}

// ---- fix round 1 (task 2) ------------------------------------------------------------------

#[test]
fn panicking_keyed_build_leaves_nothing_behind() {
    let keys = slot::<Signal<Vec<u32>>>();
    let k = keys.clone();
    let mut app = App::new(painter(), move || {
        let keys = signal(vec![1_u32]);
        k.set(Some(keys));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_keyed_children(
                root,
                move || keys.get(),
                |cx, &key| {
                    // Builds part of the row, then fails for every key from 10 on.
                    let e = row(cx, 10.0);
                    let _state = signal(key);
                    assert!(key < 10, "row {key} fails to build");
                    e
                },
            );
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    app.frame(0).expect("frame");
    let keys = take(&keys);
    let (nodes, live) = (app.layout_nodes(), app.live_reactive_nodes());
    for bad in 10..14 {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            app.update(|| keys.set(vec![1, bad]));
        }));
        assert!(result.is_err(), "the build panic reaches the flush caller");
        assert_eq!(app.layout_nodes(), nodes, "no orphaned elements");
        assert_eq!(app.live_reactive_nodes(), live, "no orphaned scopes");
    }
    // The list still works afterwards.
    app.update(|| keys.set(vec![1, 2]));
    assert_eq!(app.layout_nodes(), nodes + 1);
}

#[test]
fn keyed_same_order_does_not_relayout() {
    let keys = slot::<Signal<Vec<u32>>>();
    let k = keys.clone();
    let mut app = App::new(painter(), move || {
        let keys = signal(vec![1_u32, 2]);
        k.set(Some(keys));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_keyed_children(
                root,
                move || keys.get(),
                |cx, &key| {
                    let t = cx.text(move || format!("row {key}"), body);
                    cx.bind_layout(t, || LayoutStyle {
                        align_self: Some(Align::Start),
                        ..LayoutStyle::default()
                    });
                    t
                },
            );
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let measured = app.measure_calls();
    let keys = take(&keys);
    // The same keys again (with a duplicate that is ignored): nothing moved.
    app.update(|| keys.set(vec![1, 2, 2]));
    assert!(app.frame(0).is_none(), "nothing to lay out or paint");
    assert_eq!(app.measure_calls(), measured);
    // A real change still applies.
    app.update(|| keys.set(vec![2, 1]));
    assert!(app.frame(0).is_some());
}

// ---- transform, clip and culling ----

/// A clipping viewport at (0, 100) dp, 400 × 200, whose children are translated by
/// `(0, -shift)`: ten 400 × 100 rows at y = 0, 100, …, 900 inside it, each tappable (logged as
/// `r0`…`r9`). The first frame is drawn.
fn clipped_rows(clip: bool) -> (App, Log, Signal<f32>) {
    let log: Log = Rc::default();
    let shift = slot::<Signal<f32>>();
    let (l, sh) = (log.clone(), shift.clone());
    let mut app = App::new(painter(), move || {
        let shift = signal(0.0_f32);
        sh.set(Some(shift));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let viewport = cx.element();
            cx.bind_layout(viewport, || placed(0.0, 100.0, 400.0, 200.0));
            cx.bind_visual(viewport, move || Visual {
                clip,
                ..Visual::default()
            });
            cx.bind_transform(viewport, move || Transform::translate(0.0, -shift.get()));
            let rows: Vec<ElementId> = (0..10)
                .map(|i| {
                    let r = cx.element();
                    cx.bind_layout(r, move || placed(0.0, i as f32 * 100.0, 400.0, 100.0));
                    cx.bind_visual(r, || filled(CARD));
                    logging(
                        cx,
                        r,
                        ["r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9"][i],
                        &l,
                    );
                    r
                })
                .collect();
            cx.set_children(viewport, &rows);
            cx.set_children(root, &[viewport]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some());
    (app, log, take(&shift))
}

fn tap_at(app: &mut App, x: f32, y: f32) {
    app.pointer(down(0, x, y));
    app.pointer(up(0, x, y));
}

#[test]
fn transform_moves_paint_and_hits_without_relayout() {
    let (mut app, log, shift) = clipped_rows(false);
    let measured = app.measure_calls();
    let passes = app.layout_passes();
    app.update(|| shift.set(150.0));
    let i = testing::instances(&app.frame(0).expect("a transform change repaints").scene);
    // Row 0 at 100 - 150 = -50 (no clip: drawn off the top).
    assert_eq!(i.quads[0].bounds, [0.0, -50.0, 400.0, 100.0]);
    assert_eq!(i.quads[2].bounds, [0.0, 150.0, 400.0, 100.0]);
    assert_eq!(app.layout_passes(), passes, "no relayout");
    assert_eq!(app.measure_calls(), measured);
    // y = 160 is row 2 (drawn at 150..250), not row 0 (laid out at 100..200).
    tap_at(&mut app, 200.0, 160.0);
    assert_eq!(entries(&log), ["r2 press true", "r2 press false", "r2 tap"]);
}

#[test]
fn clip_limits_hits_to_the_clipping_box() {
    let (mut app, log, shift) = clipped_rows(true);
    // Row 2 is laid out at 300..400 dp: below the viewport (100..300), so not hit.
    tap_at(&mut app, 200.0, 350.0);
    assert!(entries(&log).is_empty(), "{:?}", entries(&log));
    // Scrolled by 150: row 3 is drawn at 250..350, cut at 300.
    app.update(|| shift.set(150.0));
    app.frame(0).expect("repaint");
    tap_at(&mut app, 200.0, 320.0);
    assert!(
        entries(&log).is_empty(),
        "outside the clip: {:?}",
        entries(&log)
    );
    tap_at(&mut app, 200.0, 290.0);
    assert_eq!(entries(&log), ["r3 press true", "r3 press false", "r3 tap"]);
}

#[test]
fn culling_skips_offscreen_elements() {
    let (mut app, _log, shift) = clipped_rows(true);
    // The root, the viewport, and rows 0 and 1 (row 2 starts at the clip's bottom edge).
    assert_eq!(app.painted_count(), 4);
    app.update(|| shift.set(450.0));
    let frame = app.frame(0).expect("repaint");
    // Rows 4 (drawn at 50..150, cut to 100..150), 5 and 6 (250..350, cut at 300).
    assert_eq!(app.painted_count(), 5);
    let quads = testing::instances(&frame.scene).quads;
    assert_eq!(quads.len(), 3, "only the visible rows paint");
    assert!(
        quads.iter().all(|q| q.clip == [0.0, 100.0, 400.0, 200.0]),
        "{quads:?}"
    );

    let (mut free, _, shift) = clipped_rows(false);
    assert_eq!(free.painted_count(), 12, "nothing is culled without a clip");
    free.update(|| shift.set(450.0));
    free.frame(0).expect("repaint");
    assert_eq!(free.painted_count(), 12);
}

#[test]
fn on_down_can_swallow_the_tap() {
    let swallow = Rc::new(Cell::new(true));
    let downs = Rc::new(Cell::new(0));
    let log: Log = Rc::default();
    let (s, d, l) = (swallow.clone(), downs.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let list = cx.element();
            cx.bind_layout(list, || placed(0.0, 0.0, 400.0, 800.0));
            cx.on_down(list, move || {
                d.set(d.get() + 1);
                s.get()
            });
            let ll = l.clone();
            cx.on_pan(list, crate::Axis::Vertical, move |e| {
                ll.borrow_mut().push(format!("pan {:?}", e.phase))
            });
            let row = cx.element();
            cx.bind_layout(row, || placed(0.0, 100.0, 400.0, 50.0));
            cx.bind_visual(row, || filled(CARD));
            logging(cx, row, "row", &l);
            cx.on_long_press(row, {
                let l = l.clone();
                move || l.borrow_mut().push("row long".to_owned())
            });
            cx.set_children(list, &[row]);
            cx.set_children(root, &[list]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");

    tap_at(&mut app, 200.0, 120.0);
    assert_eq!(downs.get(), 1);
    assert!(entries(&log).is_empty(), "swallowed: {:?}", entries(&log));
    // A held swallowed touch does not long-press, and a drag still pans.
    app.pointer(down(0, 200.0, 120.0));
    assert_eq!(app.next_deadline_ns(), None, "no long-press timer");
    app.pointer(mv(0, 200.0, 140.0));
    app.pointer(up(0, 200.0, 140.0));
    assert_eq!(entries(&log), ["pan Start", "pan End"]);
    log.borrow_mut().clear();

    // A second pointer does not reach `on_down`.
    app.pointer(down(0, 200.0, 120.0));
    app.pointer(down(1, 200.0, 120.0));
    assert_eq!(downs.get(), 3);
    app.pointer(PointerEvent::cancel(0));

    swallow.set(false);
    tap_at(&mut app, 200.0, 120.0);
    assert_eq!(
        entries(&log),
        ["row press true", "row press false", "row tap"]
    );
}

#[test]
fn shadow_reaching_into_the_clip_is_not_culled() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let viewport = cx.element();
            cx.bind_layout(viewport, || placed(0.0, 100.0, 400.0, 200.0));
            cx.bind_visual(viewport, || Visual {
                clip: true,
                ..Visual::default()
            });
            // 6 dp below the clip, with a 4 dp blur: its 3-sigma shadow reaches 12 dp up.
            let card = cx.element();
            cx.bind_layout(card, || placed(0.0, 206.0, 400.0, 50.0));
            cx.bind_visual(card, || Visual {
                background: Some(CARD),
                shadow: Some(ShadowStyle {
                    dy: 0.0,
                    blur: 4.0,
                    color: SHADE,
                }),
                ..Visual::default()
            });
            cx.set_children(viewport, &[card]);
            cx.set_children(root, &[viewport]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let i = testing::instances(&app.frame(0).expect("frame").scene);
    assert_eq!(i.shadows.len(), 1, "the shadow shows inside the clip");
    assert!(i.quads.is_empty(), "the card itself is clipped away");
}

// ---- pass-through and back ------------------------------------------------------------------

/// A button at (100, 100) dp, 100 × 50, under a full-screen overlay whose own box passes
/// input through while `through` is true, with a small button of its own at (300, 600).
fn overlay_app(through: bool) -> (App, Log, Signal<bool>) {
    let log: Log = Rc::default();
    let l = log.clone();
    let s = slot::<Signal<bool>>();
    let out = s.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let flag = signal(through);
            out.set(Some(flag));
            let root = cx.element();
            let button = cx.element();
            cx.bind_layout(button, || placed(100.0, 100.0, 100.0, 50.0));
            logging(cx, button, "below", &l);
            let overlay = cx.element();
            cx.bind_layout(overlay, || placed(0.0, 0.0, 400.0, 800.0));
            cx.bind_visual(overlay, || filled(SHADE));
            cx.bind_pass_through(overlay, move || flag.get());
            let inner = cx.element();
            cx.bind_layout(inner, || placed(300.0, 600.0, 50.0, 50.0));
            logging(cx, inner, "inner", &l);
            cx.set_children(overlay, &[inner]);
            cx.set_children(root, &[button, overlay]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    (app, log, take(&s))
}

fn tap_point(app: &mut App, x: f32, y: f32) {
    app.pointer(down(0, x, y));
    app.pointer(up(0, x, y));
}

#[test]
fn pass_through_box_lets_input_reach_what_is_below() {
    let (mut app, log, through) = overlay_app(true);
    tap_point(&mut app, 150.0, 125.0);
    assert_eq!(
        entries(&log),
        ["below press true", "below press false", "below tap"]
    );
    // Its children are still hit where they are.
    log.borrow_mut().clear();
    tap_point(&mut app, 320.0, 620.0);
    assert_eq!(
        entries(&log),
        ["inner press true", "inner press false", "inner tap"]
    );

    // Turned off, the overlay blocks again at once, before any frame.
    log.borrow_mut().clear();
    app.update(|| through.set(false));
    tap_point(&mut app, 150.0, 125.0);
    assert!(entries(&log).is_empty(), "{:?}", entries(&log));
    tap_point(&mut app, 320.0, 620.0);
    assert_eq!(
        entries(&log),
        ["inner press true", "inner press false", "inner tap"]
    );
}

#[test]
fn pass_through_paints_as_usual() {
    let (mut app, _, through) = overlay_app(false);
    app.update(|| through.set(true));
    assert!(app.frame(1).is_none(), "input only: nothing to repaint");
    app.repaint_all();
    let quads = testing::instances(&app.frame(2).expect("frame").scene).quads;
    assert_eq!(quads.len(), 1, "the overlay still paints");
    assert_eq!(quads[0].fill, lin(SHADE));
}

type BackLog = Rc<RefCell<Vec<(&'static str, BackEvent)>>>;

/// Registers a back handler on a new element that logs under `name` and returns `handled`.
fn back_target(
    cx: &mut BuildCx,
    name: &'static str,
    enabled: Signal<bool>,
    handled: bool,
    log: &BackLog,
) -> ElementId {
    let e = cx.element();
    let l = log.clone();
    cx.on_back(e, enabled, move |ev| {
        l.borrow_mut().push((name, ev));
        handled
    });
    e
}

#[test]
fn back_goes_to_the_latest_live_handler() {
    let log: BackLog = Rc::default();
    let l = log.clone();
    let scope = slot::<Scope>();
    let sc = scope.clone();
    let enabled = slot::<Signal<bool>>();
    let en = enabled.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let on = signal(true);
            en.set(Some(on));
            let off = signal(false);
            let first = back_target(cx, "first", off, false, &l);
            let inner = create_scope(None);
            sc.set(Some(inner));
            let second = inner.run(|| back_target(cx, "second", on, true, &l));
            cx.set_children(root, &[first, second]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");

    assert!(app.can_go_back(), "the latest handler is enabled");
    assert!(app.back(BackEvent::Invoked));
    assert_eq!(*log.borrow(), [("second", BackEvent::Invoked)]);

    // Fractions are clamped to 0..=1; a NaN one is dropped.
    log.borrow_mut().clear();
    assert!(app.back(BackEvent::Progress { fraction: 2.0 }));
    assert!(app.back(BackEvent::Progress { fraction: -1.0 }));
    assert!(!app.back(BackEvent::Progress { fraction: f32::NAN }));
    assert!(app.back(BackEvent::Progress {
        fraction: f32::INFINITY
    }));
    assert_eq!(
        *log.borrow(),
        [
            ("second", BackEvent::Progress { fraction: 1.0 }),
            ("second", BackEvent::Progress { fraction: 0.0 }),
            ("second", BackEvent::Progress { fraction: 1.0 }),
        ]
    );

    app.update(|| take(&enabled).set(false));
    assert!(!app.can_go_back(), "follows the enabled signal");

    // Gone with its scope: the earlier one gets the events.
    log.borrow_mut().clear();
    app.update(|| take(&scope).dispose());
    assert!(!app.can_go_back(), "the first handler is disabled");
    assert!(!app.back(BackEvent::Started {
        edge: BackEdge::Left
    }));
    assert_eq!(
        *log.borrow(),
        [(
            "first",
            BackEvent::Started {
                edge: BackEdge::Left
            }
        )]
    );
}

#[test]
fn back_without_a_handler_is_not_handled() {
    let (mut app, _) = buttons(1.0);
    assert!(!app.can_go_back());
    for e in [
        BackEvent::Started {
            edge: BackEdge::Right,
        },
        BackEvent::Progress { fraction: 0.5 },
        BackEvent::Cancelled,
        BackEvent::Invoked,
    ] {
        assert!(!app.back(e), "{e:?}");
    }
    assert!(app.frame(1).is_none(), "nothing changed");
}

#[test]
fn panicking_back_handler_is_kept() {
    let calls = Rc::new(Cell::new(0));
    let c = calls.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let on = signal(true);
            cx.on_back(root, on, move |_| {
                c.set(c.get() + 1);
                if c.get() == 1 {
                    panic!("first back fails");
                }
                true
            });
            root
        }
    });
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.back(BackEvent::Invoked)
    }));
    assert!(failed.is_err());
    assert!(app.back(BackEvent::Invoked), "the handler is still there");
    assert_eq!(calls.get(), 2);
}

#[test]
fn boxed_views_build() {
    let mut app = App::new(painter(), || {
        let inner: Box<dyn View> = Box::new(|cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_visual(e, || filled(CARD));
            e
        });
        let outer: Box<dyn View> = Box::new(inner);
        outer
    });
    app.set_viewport(10, 10, 1.0);
    let frame = app.frame(0).expect("frame");
    // The boxed view is the root: its background is the clear colour, not a quad.
    assert_eq!(frame.clear, CARD);
    assert!(testing::instances(&frame.scene).quads.is_empty());
}

/// A 100 × 50 dp button at (100, 100) dp built in a child scope, whose tap runs `tapped`; and
/// the scope. The first frame is drawn.
fn button_in_scope(mut tapped: impl FnMut(Signal<u32>) + 'static) -> (App, Scope) {
    let scope = slot::<Scope>();
    let s = scope.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let child = create_scope(None);
            s.set(Some(child));
            let button = child.run(|| {
                // State of the button's own scope, as a widget would keep.
                let state = signal(0_u32);
                let b = cx.element();
                cx.bind_layout(b, || placed(100.0, 100.0, 100.0, 50.0));
                cx.on_tap(b, move || tapped(state));
                b
            });
            cx.set_children(root, &[button]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let child = take(&scope);
    (app, child)
}

fn tap_button(app: &mut App) {
    app.pointer(down(0, 150.0, 125.0));
    app.pointer(up(0, 150.0, 125.0));
}

#[test]
fn timer_set_in_handler_dies_with_the_element_scope() {
    let fired = Rc::new(Cell::new(false));
    let f = fired.clone();
    let (mut app, child) = button_in_scope(move |state| {
        let f = f.clone();
        crate::after(100, move || {
            state.set(1);
            f.set(true);
        });
    });
    tap_button(&mut app);
    app.update(|| child.dispose());
    // The timer went with the scope: it never fires (and never writes the dead state).
    for ms in [50, 150, 300] {
        app.frame(ms * 1_000_000);
    }
    assert!(!fired.get(), "the timer was dropped unrun");
    assert!(app.next_deadline_ns().is_none());
}

#[test]
fn signal_created_in_handler_is_freed_with_the_element_scope() {
    let made: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let m = made.clone();
    let (mut app, child) = button_in_scope(move |_| m.set(Some(signal(7_u32))));
    // The nodes the button's scope owns besides what the tap makes.
    let with_button = app.live_reactive_nodes();
    tap_button(&mut app);
    // Two nodes: each handler call runs in a scope of its own (kept until the next call,
    // since this one made something), and the signal the call made inside it.
    assert_eq!(
        app.live_reactive_nodes(),
        with_button + 2,
        "the tap made one signal, in its call scope"
    );
    app.update(|| child.dispose());
    let after_dispose = app.live_reactive_nodes();

    let (mut control, control_child) = button_in_scope(|_| {});
    let base = control.live_reactive_nodes();
    control.update(|| control_child.dispose());
    let freed = base - control.live_reactive_nodes();
    assert_eq!(
        after_dispose,
        with_button - freed,
        "the handler's signal went with the scope"
    );
}

#[test]
fn ticker_started_in_handler_stops_with_the_element_scope() {
    let ticks = Rc::new(Cell::new(0_u32));
    let t = ticks.clone();
    let (mut app, child) = button_in_scope(move |_| {
        let t = t.clone();
        crate::ticker(move |_| {
            t.set(t.get() + 1);
            true
        })
        .start();
    });
    tap_button(&mut app);
    assert!(
        app.frame(16_000_000).is_some_and(|f| f.wants_next),
        "the ticker runs"
    );
    app.frame(32_000_000);
    let before = ticks.get();
    assert!(before > 0, "it ticked");
    app.update(|| child.dispose());
    let wants = app.frame(48_000_000).is_some_and(|f| f.wants_next);
    app.frame(64_000_000);
    assert_eq!(ticks.get(), before, "no tick after the scope died");
    assert!(!wants, "and no frames asked for");
}

// ---- pointer positions and on-top painting --------------------------------------------------

/// A 400 × 800 dp viewport at `scale` with a parent at (50, 60) dp, 300 × 300, with 10 dp
/// padding, that translates its children by (5, -7): its first child, a 100 × 80 dp box, is
/// drawn at (65, 63) dp. `wire` registers the handlers on that child.
fn local_app(scale: f32, wire: impl FnOnce(&mut BuildCx, ElementId) + 'static) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let parent = cx.element();
            cx.bind_layout(parent, || LayoutStyle {
                padding: Edges::all(10.0),
                align_items: Align::Start,
                ..placed(50.0, 60.0, 300.0, 300.0)
            });
            cx.bind_transform(parent, || Transform::translate(5.0, -7.0));
            let child = cx.element();
            cx.bind_layout(child, || sized(100.0, 80.0));
            cx.bind_visual(child, || filled(CARD));
            wire(cx, child);
            cx.set_children(parent, &[child]);
            cx.set_children(root, &[parent]);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    assert!(app.frame(0).is_some());
    app
}

#[test]
fn tap_at_reports_local_position() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = local_app(2.0, move |cx, child| {
        let l2 = l.clone();
        cx.on_tap(child, move || l2.borrow_mut().push("tap".to_owned()));
        cx.on_tap_at(child, move |x, y| {
            l.borrow_mut().push(format!("tap at {x} {y}"))
        });
    });
    // Down at (75, 73) dp, up 3 dp away: the position is where it went down.
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, 150.0, 146.0, 0));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, 156.0, 146.0, 0));
    assert_eq!(entries(&log), ["tap", "tap at 10 10"], "both handlers fire");

    // `on_tap_at` alone makes the element pressable.
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = local_app(1.0, move |cx, child| {
        cx.on_tap_at(child, move |x, y| l.borrow_mut().push(format!("{x} {y}")));
    });
    tap_at(&mut app, 164.0, 142.5);
    assert_eq!(entries(&log), ["99 79.5"]);
}

#[test]
fn long_press_at_reports_local_position() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = local_app(2.0, move |cx, child| {
        let l2 = l.clone();
        cx.on_long_press(child, move || l2.borrow_mut().push("long".to_owned()));
        cx.on_long_press_at(child, move |x, y| {
            l.borrow_mut().push(format!("long at {x} {y}"))
        });
    });
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, 170.0, 166.0, 0));
    assert_eq!(app.next_deadline_ns(), Some(500_000_000));
    app.frame(500_000_000);
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        170.0,
        166.0,
        600_000_000,
    ));
    assert_eq!(entries(&log), ["long", "long at 20 20"]);
}

/// Two overlapping siblings `a` (first, 0..200) and `b` (second, 100..300) on both axes; `a`
/// has a child `c` at (150, 150) dp, 100 × 100, on top when `on_top`. All three log their taps.
/// Returns `c` too.
fn overlapping(on_top: bool) -> (App, Log, ElementId) {
    let log: Log = Rc::default();
    let l = log.clone();
    let made = slot::<ElementId>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let a = cx.element();
            cx.bind_layout(a, || placed(0.0, 0.0, 200.0, 200.0));
            cx.bind_visual(a, || filled(CARD));
            logging(cx, a, "a", &l);
            let c = cx.element();
            cx.bind_layout(c, || placed(150.0, 150.0, 100.0, 100.0));
            cx.bind_visual(c, || filled(OTHER));
            logging(cx, c, "c", &l);
            cx.set_on_top(c, on_top);
            cx.set_children(a, &[c]);
            m.set(Some(c));
            let b = cx.element();
            cx.bind_layout(b, || placed(100.0, 100.0, 200.0, 200.0));
            cx.bind_visual(b, || filled(EDGE));
            logging(cx, b, "b", &l);
            cx.set_children(root, &[a, b]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    (app, log, take(&made))
}

#[test]
fn on_top_paints_last_and_hits_first() {
    let (mut app, log, _) = overlapping(false);
    let fills: Vec<_> = testing::instances(&app.frame(0).expect("frame").scene)
        .quads
        .iter()
        .map(|q| q.fill)
        .collect();
    assert_eq!(fills, [lin(CARD), lin(OTHER), lin(EDGE)], "in tree order");
    tap_at(&mut app, 175.0, 175.0);
    assert_eq!(entries(&log), ["b press true", "b press false", "b tap"]);

    let (mut app, log, _) = overlapping(true);
    let i = testing::instances(&app.frame(0).expect("frame").scene);
    let fills: Vec<_> = i.quads.iter().map(|q| q.fill).collect();
    assert_eq!(fills, [lin(CARD), lin(EDGE), lin(OTHER)], "c after b");
    assert_eq!(
        i.quads[2].bounds,
        [150.0, 150.0, 100.0, 100.0],
        "laid out in place"
    );
    tap_at(&mut app, 175.0, 175.0);
    assert_eq!(entries(&log), ["c press true", "c press false", "c tap"]);
    log.borrow_mut().clear();
    // Outside `c`, `b` still covers `a`.
    tap_at(&mut app, 120.0, 120.0);
    assert_eq!(entries(&log), ["b press true", "b press false", "b tap"]);
}

#[test]
fn on_top_ignores_ancestor_clip() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let viewport = cx.element();
            cx.bind_layout(viewport, || placed(0.0, 100.0, 400.0, 200.0));
            cx.bind_visual(viewport, || Visual {
                clip: true,
                opacity: 0.5,
                ..Visual::default()
            });
            cx.bind_transform(viewport, || Transform::translate(0.0, -10.0));
            // Half outside the clip, and one wholly below it.
            let half = cx.element();
            cx.bind_layout(half, || placed(0.0, 160.0, 100.0, 100.0));
            cx.bind_visual(half, || filled(CARD));
            logging(cx, half, "half", &l);
            cx.set_on_top(half, true);
            let below = cx.element();
            cx.bind_layout(below, || placed(200.0, 400.0, 100.0, 50.0));
            cx.bind_visual(below, || filled(EDGE));
            logging(cx, below, "below", &l);
            cx.set_on_top(below, true);
            cx.set_children(viewport, &[half, below]);
            cx.set_children(root, &[viewport]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let i = testing::instances(&app.frame(0).expect("frame").scene);
    let no_clip = framebind_render::scene::NO_CLIP;
    let no_clip = [no_clip.x, no_clip.y, no_clip.w, no_clip.h];
    assert_eq!(i.quads.len(), 2, "neither is culled");
    assert_eq!(i.quads[0].bounds, [0.0, 250.0, 100.0, 100.0]);
    assert_eq!(i.quads[1].bounds, [200.0, 490.0, 100.0, 50.0]);
    assert!(i.quads.iter().all(|q| q.clip == no_clip), "{:?}", i.quads);
    assert_eq!(
        i.quads[0].fill,
        lin(Rgba(200, 200, 200, 128)),
        "the inherited opacity"
    );
    // Hit where they are drawn, outside the clip too.
    tap_at(&mut app, 50.0, 330.0);
    tap_at(&mut app, 250.0, 500.0);
    assert_eq!(
        entries(&log),
        [
            "half press true",
            "half press false",
            "half tap",
            "below press true",
            "below press false",
            "below tap"
        ]
    );
}

#[test]
fn press_names_what_each_touch_and_click_presses() {
    type Parts = (ElementId, ElementId, ElementId, Signal<Option<ElementId>>);
    let parts = slot::<Parts>();
    let runs = Rc::new(Cell::new(0_u32));
    let (p, r) = (parts.clone(), runs.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || sized(400.0, 700.0));
            // A button with a label inside, and a box with no handler.
            let button = cx.element();
            cx.bind_layout(button, || placed(100.0, 100.0, 200.0, 60.0));
            cx.on_tap(button, || {});
            let label = cx.text(|| "Save".to_string(), body);
            cx.set_children(button, &[label]);
            let plain = cx.element();
            cx.bind_layout(plain, || placed(100.0, 300.0, 100.0, 50.0));
            cx.set_children(root, &[button, plain]);
            let press = cx.env().press;
            crate::effect(move || {
                press.with(|_| ());
                r.set(r.get() + 1);
            });
            p.set(Some((root, button, plain, press)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let (root, button, plain, press) = take(&parts);
    let pressed = |app: &mut App| app.update(move || press.get_untracked());
    assert_eq!(pressed(&mut app), None, "nothing pressed at start");
    let tap = |app: &mut App, x: f32, y: f32| {
        app.pointer(down(0, x, y));
        app.pointer(up(0, x, y));
    };

    // A touch on the label presses the button its press goes to.
    tap(&mut app, 110.0, 110.0);
    assert_eq!(pressed(&mut app), Some(button));
    // Each press is written, the same element again too.
    let before = runs.get();
    tap(&mut app, 120.0, 120.0);
    assert_eq!(runs.get(), before + 1);
    // With no handler on the path, the innermost element hit; on nothing, `None`.
    tap(&mut app, 110.0, 310.0);
    assert_eq!(pressed(&mut app), Some(plain));
    tap(&mut app, 10.0, 10.0);
    assert_eq!(pressed(&mut app), Some(root));
    tap(&mut app, 10.0, 750.0);
    assert_eq!(pressed(&mut app), None);

    // A second pointer presses nothing.
    app.pointer(down(0, 110.0, 310.0));
    app.pointer(down(1, 110.0, 110.0));
    assert_eq!(pressed(&mut app), Some(plain));
    app.pointer(up(1, 110.0, 110.0));
    app.pointer(up(0, 110.0, 310.0));

    // An accessibility click presses its target.
    app.accessibility_tree();
    let node = app.a11y_node(button).expect("the button has a node");
    assert!(app.accessibility_action(accesskit::ActionRequest {
        action: accesskit::Action::Click,
        target_tree: accesskit::TreeId::ROOT,
        target_node: node,
        data: None,
    }));
    assert_eq!(pressed(&mut app), Some(button));
}

#[test]
fn within_follows_the_subtree() {
    type Test = Rc<RefCell<Option<Box<dyn Fn(ElementId) -> bool>>>>;
    let test: Test = Rc::default();
    let parts = slot::<[ElementId; 6]>();
    let (t, p) = (test.clone(), parts.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let a = cx.element();
            let b = cx.element();
            let top = cx.element();
            cx.set_on_top(top, true);
            cx.set_children(a, &[b, top]);
            let c = cx.element();
            cx.set_children(root, &[a, c]);
            let scope = create_scope(Scope::current());
            let gone = scope.run(|| cx.element());
            cx.set_children(a, &[b, top, gone]);
            scope.dispose();
            *t.borrow_mut() = Some(Box::new(cx.within(a)));
            p.set(Some([root, a, b, top, c, gone]));
            root
        }
    });
    let [root, a, b, top, c, gone] = take(&parts);
    let inside = |e| (test.borrow().as_ref().expect("built"))(e);
    assert!(inside(a), "the root of the subtree");
    assert!(inside(b));
    assert!(inside(top), "an on-top descendant");
    assert!(!inside(root));
    assert!(!inside(c));
    assert!(!inside(gone), "a removed element");
    // Moved out, it is out.
    app.with_cx(|cx| cx.set_children(c, &[b]));
    assert!(!inside(b));
    // While the tree is borrowed it cannot tell: false, with no panic.
    app.with_cx(|cx| {
        let _changing = cx.tree.borrow_mut();
        assert!(!inside(a));
    });
}

// ---- 2d-3: input and gestures --------------------------------------------------------------

fn fills(app: &mut App) -> Vec<[f32; 4]> {
    let frame = app.frame(0).expect("a repaint");
    testing::instances(&frame.scene)
        .quads
        .iter()
        .map(|q| q.fill)
        .collect()
}

#[test]
fn both_tap_handlers_panicking_re_raise_the_first() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = local_app(1.0, move |cx, child| {
        let l2 = l.clone();
        cx.on_tap(child, move || {
            l2.borrow_mut().push("tap".to_owned());
            panic!("first");
        });
        cx.on_tap_at(child, move |_, _| {
            l.borrow_mut().push("tap at".to_owned());
            panic!("second");
        });
    });
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        tap_at(&mut app, 100.0, 100.0);
    }));
    let payload = ran.expect_err("the handlers panicked");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"first"));
    assert_eq!(entries(&log), ["tap", "tap at"], "both ran");
    // Both handlers were kept.
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        tap_at(&mut app, 100.0, 100.0);
    }));
    assert!(ran.is_err());
    assert_eq!(entries(&log), ["tap", "tap at", "tap", "tap at"]);
}

#[test]
fn element_removed_between_down_and_up_gets_no_call() {
    // Each case is its own gesture on a fresh element, removed after the Down: the tap (at the
    // Up) or the long press (at the 500 ms frame) comes with no paint since the removal, or
    // after one. None of them is called, and none panics on a missing origin.
    for (paint, long) in [(false, false), (false, true), (true, false), (true, true)] {
        let log: Log = Rc::default();
        let scope = slot::<Scope>();
        let (l, s) = (log.clone(), scope.clone());
        let mut app = local_app(1.0, move |cx, child| {
            let inner = create_scope(Scope::current());
            s.set(Some(inner));
            inner.run(|| {
                let e = cx.element();
                cx.bind_layout(e, || sized(50.0, 50.0));
                let l2 = l.clone();
                cx.on_tap_at(e, move |x, y| l2.borrow_mut().push(format!("tap {x} {y}")));
                cx.on_long_press_at(e, move |x, y| l.borrow_mut().push(format!("long {x} {y}")));
                cx.set_children(child, &[e]);
            });
        });
        let painted = app.painted_count();
        app.pointer(down(0, 70.0, 70.0));
        let inner = take(&scope);
        app.update(|| inner.dispose());
        if paint {
            app.frame(0).expect("the removal repaints");
            assert!(app.painted_count() < painted, "the paint dropped it");
        } else {
            assert_eq!(app.painted_count(), painted, "still the old paint");
        }
        // The long press's timer fires at the start of the frame, before it paints.
        let up_ms = if long {
            app.frame(500_000_000);
            600
        } else {
            10
        };
        app.pointer(PointerEvent::touch(
            PointerPhase::Up,
            0,
            70.0,
            70.0,
            up_ms * 1_000_000,
        ));
        assert!(
            entries(&log).is_empty(),
            "paint {paint}, long {long}: {:?}",
            entries(&log)
        );
    }
}

#[test]
fn long_press_at_alone_is_a_long_press() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = local_app(1.0, move |cx, child| {
        cx.on_long_press_at(child, move |x, y| {
            l.borrow_mut().push(format!("long at {x} {y}"))
        });
    });
    // The child's border box is at (65, 63) dp.
    app.pointer(down(0, 100.0, 100.0));
    assert_eq!(app.next_deadline_ns(), Some(500_000_000));
    app.frame(500_000_000);
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        100.0,
        100.0,
        600_000_000,
    ));
    assert_eq!(entries(&log), ["long at 35 37"]);
}

#[test]
fn on_top_inside_on_top_paints_and_hits_after_it() {
    // `overlapping(true)`'s `c` gets a child `d` at (175, 175) dp, 50 × 50, on top as well.
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let a = cx.element();
            cx.bind_layout(a, || placed(0.0, 0.0, 200.0, 200.0));
            cx.bind_visual(a, || filled(CARD));
            logging(cx, a, "a", &l);
            let c = cx.element();
            cx.bind_layout(c, || placed(150.0, 150.0, 100.0, 100.0));
            cx.bind_visual(c, || filled(OTHER));
            logging(cx, c, "c", &l);
            cx.set_on_top(c, true);
            let d = cx.element();
            cx.bind_layout(d, || placed(25.0, 25.0, 50.0, 50.0));
            cx.bind_visual(d, || filled(INK));
            logging(cx, d, "d", &l);
            cx.set_on_top(d, true);
            cx.set_children(c, &[d]);
            cx.set_children(a, &[c]);
            let b = cx.element();
            cx.bind_layout(b, || placed(100.0, 100.0, 200.0, 200.0));
            cx.bind_visual(b, || filled(EDGE));
            logging(cx, b, "b", &l);
            cx.set_children(root, &[a, b]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert_eq!(
        fills(&mut app),
        [lin(CARD), lin(EDGE), lin(OTHER), lin(INK)],
        "c over b, d over c"
    );
    tap_at(&mut app, 200.0, 200.0);
    assert_eq!(entries(&log), ["d press true", "d press false", "d tap"]);
    log.borrow_mut().clear();
    tap_at(&mut app, 160.0, 160.0);
    assert_eq!(entries(&log), ["c press true", "c press false", "c tap"]);
}

#[test]
fn set_on_top_toggles_after_the_first_frame() {
    let (mut app, log, c) = overlapping(false);
    assert_eq!(fills(&mut app), [lin(CARD), lin(OTHER), lin(EDGE)]);
    app.with_cx(|cx| cx.set_on_top(c, true));
    assert_eq!(
        fills(&mut app),
        [lin(CARD), lin(EDGE), lin(OTHER)],
        "now on top"
    );
    tap_at(&mut app, 175.0, 175.0);
    assert_eq!(entries(&log), ["c press true", "c press false", "c tap"]);
    log.borrow_mut().clear();
    app.with_cx(|cx| cx.set_on_top(c, false));
    assert_eq!(
        fills(&mut app),
        [lin(CARD), lin(OTHER), lin(EDGE)],
        "back in place"
    );
    tap_at(&mut app, 175.0, 175.0);
    assert_eq!(entries(&log), ["b press true", "b press false", "b tap"]);
    // Setting the same value again repaints nothing.
    app.with_cx(|cx| cx.set_on_top(c, false));
    assert!(app.frame(0).is_none());
}

// ---- host-fed env -----------------------------------------------------------------------

/// An app whose root reads every host-fed env value: the safe area pads it, the emoji state
/// colours it, the stats line is its text. Returns the app (one frame drawn) and its env.
fn host_fed_app() -> (App, Env) {
    let made = slot::<Env>();
    let m = Rc::clone(&made);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            m.set(Some(env));
            let root = cx.element();
            cx.bind_layout(root, move || LayoutStyle {
                padding: env.safe_area.get(),
                ..LayoutStyle::default()
            });
            cx.bind_visual(root, move || {
                filled(match env.color_emoji.get() {
                    None => CARD,
                    Some(true) => INK,
                    Some(false) => OTHER,
                })
            });
            let t = cx.text(move || env.frame_stats.get(), body);
            cx.set_children(root, &[t]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some(), "the first frame");
    (app, take(&made))
}

#[test]
fn host_fed_env_values_start_empty() {
    let (mut app, env) = host_fed_app();
    let (system, over, area, color, stats, show) = app.update(|| {
        (
            env.system_dark.get_untracked(),
            env.dark_override.get_untracked(),
            env.safe_area.get_untracked(),
            env.color_emoji.get_untracked(),
            env.frame_stats.get_untracked(),
            env.show_frame_stats.get_untracked(),
        )
    });
    assert!(!system);
    assert_eq!(over, None);
    assert_eq!(area, Edges::ZERO);
    assert_eq!(color, None);
    assert_eq!(stats, "");
    assert!(!show, "no stats line unless the app asks for one");
    assert!(!app.shows_frame_stats());
    app.update(|| env.show_frame_stats.set(true));
    assert!(app.shows_frame_stats());
}

fn report_of(render_ns: u64) -> crate::FrameReport {
    let mut report = crate::FrameReport::new();
    report.render_ns = render_ns;
    report
}

#[test]
fn set_frame_report_is_ignored_when_hidden() {
    let (mut app, env) = host_fed_app();
    assert_eq!(app.update(|| env.frame_report.get_untracked()), None);
    app.set_frame_report(report_of(5));
    assert_eq!(
        app.update(|| env.frame_report.get_untracked()),
        None,
        "nothing is written while the app shows no statistics"
    );
    app.update(|| env.show_frame_stats.set(true));
    app.set_frame_report(report_of(6));
    assert_eq!(
        app.update(|| env.frame_report.get_untracked()),
        Some(report_of(6))
    );
    app.update(|| env.show_frame_stats.set(false));
    app.set_frame_report(report_of(7));
    assert_eq!(
        app.update(|| env.frame_report.get_untracked()),
        Some(report_of(6)),
        "hiding the line stops the writes"
    );
}

#[test]
fn the_same_frame_report_writes_nothing() {
    let (mut app, env) = host_fed_app();
    app.update(|| env.show_frame_stats.set(true));
    let runs = Rc::new(Cell::new(0));
    let r = Rc::clone(&runs);
    app.update(move || {
        crate::effect(move || {
            env.frame_report.with(|_| ());
            r.set(r.get() + 1);
        });
    });
    let first = runs.get();
    app.set_frame_report(report_of(5));
    assert_eq!(runs.get(), first + 1, "a new report runs what reads it");
    app.set_frame_report(report_of(5));
    assert_eq!(runs.get(), first + 1, "the same report writes nothing");
    app.set_frame_report(report_of(6));
    assert_eq!(runs.get(), first + 2);
}

#[test]
fn dark_follows_the_system_until_the_app_overrides() {
    let (mut app, env) = host_fed_app();
    app.set_system_dark(true);
    assert!(app.update(|| env.dark.get_untracked()));
    app.update(|| env.dark_override.set(Some(false)));
    assert!(!app.update(|| env.dark.get_untracked()));
    app.set_system_dark(false);
    app.update(|| env.dark_override.set(None));
    assert!(!app.update(|| env.dark.get_untracked()));
    app.set_system_dark(true);
    assert!(app.update(|| env.dark.get_untracked()));
    app.update(|| env.dark_override.set(Some(true)));
    app.set_system_dark(false);
    assert!(
        app.update(|| env.dark.get_untracked()),
        "the app's choice wins"
    );
}

#[test]
fn system_dark_repaints_the_default_clear_color() {
    // Nothing reads `dark` and the root has no background: only the default clear changes.
    let mut app = App::new(painter(), || |cx: &mut BuildCx| cx.element());
    app.set_viewport(100, 100, 1.0);
    assert_eq!(app.frame(0).expect("frame").clear, Rgba(255, 255, 255, 255));
    app.set_system_dark(true);
    let frame = app.frame(0).expect("the default clear color changed");
    assert_eq!(frame.clear, Rgba(0, 0, 0, 255));
    app.set_system_dark(true);
    assert!(app.frame(0).is_none(), "the same value");
}

#[test]
fn dark_is_held_to_the_choice_once_the_host_or_app_set_one() {
    let made = slot::<Env>();
    let m = Rc::clone(&made);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            m.set(Some(cx.env()));
            cx.element()
        }
    });
    let env = take(&made);
    // Before any choice, a direct write sets `dark`.
    app.update(|| env.dark.set(true));
    assert!(app.update(|| env.dark.get_untracked()));
    app.update(|| env.dark.set(false));
    // Once the system setting came, it is what `dark` shows: a direct write is undone.
    app.set_system_dark(true);
    app.update(|| env.dark.set(false));
    assert!(app.update(|| env.dark.get_untracked()));
    app.update(|| env.dark_override.set(Some(false)));
    app.update(|| env.dark.set(true));
    assert!(!app.update(|| env.dark.get_untracked()));
}

#[test]
fn start_values_do_not_take_dark_over() {
    let made = slot::<Env>();
    let m = Rc::clone(&made);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            m.set(Some(cx.env()));
            cx.element()
        }
    });
    let env = take(&made);
    // A light system and no override are the start values: setting them changes nothing, so
    // a direct write still sets `dark`.
    app.set_system_dark(false);
    app.update(|| env.dark_override.set(None));
    app.update(|| env.dark.set(true));
    assert!(app.update(|| env.dark.get_untracked()));
    // Once one has left its start value, it holds for good, also after going back to it.
    app.set_system_dark(true);
    app.set_system_dark(false);
    app.update(|| env.dark.set(true));
    assert!(!app.update(|| env.dark.get_untracked()));
}

#[test]
fn a_system_change_the_override_absorbs_requests_no_frame() {
    // The bare root, and a root whose binding reads `dark`; each hands out its env.
    let made = slot::<Env>();
    let (m1, m2) = (Rc::clone(&made), Rc::clone(&made));
    let bare = move || {
        move |cx: &mut BuildCx| {
            m1.set(Some(cx.env()));
            cx.element()
        }
    };
    let bound = move || {
        move |cx: &mut BuildCx| {
            m2.set(Some(cx.env()));
            let root = cx.element();
            let dark = cx.env().dark;
            cx.bind_visual(root, move || {
                filled(if dark.get() { ROOT_BG } else { CARD })
            });
            root
        }
    };
    let apps = [
        (App::new(painter(), bare), take(&made)),
        (App::new(painter(), bound), take(&made)),
    ];
    for (i, (mut app, env)) in apps.into_iter().enumerate() {
        app.set_viewport(100, 100, 1.0);
        app.update(|| env.dark_override.set(Some(true)));
        assert!(app.frame(0).is_some(), "app {i}: the first frame");
        assert!(app.frame(0).is_none(), "app {i}: idle");
        // The app chose dark: the system going light changes nothing on screen.
        app.set_system_dark(false);
        assert!(
            app.update(|| env.dark.get_untracked()),
            "app {i}: still dark"
        );
        assert!(
            app.frame(0).is_none(),
            "app {i}: the change was absorbed, nothing changed"
        );
        app.update(|| env.dark_override.set(None));
        assert!(!app.update(|| env.dark.get_untracked()), "app {i}: light");
        assert!(
            app.frame(0).is_some(),
            "app {i}: a real change still repaints"
        );
    }
}

#[test]
fn a_dark_change_repaints_even_when_an_effect_panics_in_that_flush() {
    // Nothing binds `dark`: only the default clear color shows the change. The effect reads
    // `dark` and panics once it is true, in the same flush that `follow_theme` turned it on.
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let dark = cx.env().dark;
            crate::effect(move || assert!(!dark.get(), "the effect fails on dark"));
            cx.element()
        }
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some(), "the first frame");
    assert!(app.frame(0).is_none(), "idle");
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.set_system_dark(true);
    }));
    assert!(failed.is_err(), "the effect's panic propagates");
    assert!(
        app.frame(0).is_some(),
        "the dark change still asks for a repaint"
    );
}

#[test]
fn safe_area_drops_bad_sides() {
    let (mut app, env) = host_fed_app();
    app.set_safe_area(Edges {
        top: f32::NAN,
        end: -4.0,
        bottom: f32::INFINITY,
        start: 8.0,
    });
    let got = app.update(|| env.safe_area.get_untracked());
    assert_eq!(
        got,
        Edges {
            top: 0.0,
            end: 0.0,
            bottom: 0.0,
            start: 8.0
        }
    );
    assert!(app.frame(0).is_some(), "the padding changed");
}

#[test]
fn setting_the_same_host_value_requests_no_frame() {
    let (mut app, env) = host_fed_app();
    let area = Edges::all(5.0);
    app.set_safe_area(area);
    app.set_color_emoji(true);
    app.set_frame_stats("ui 1 ms".to_owned());
    app.set_system_dark(true);
    assert!(app.frame(0).is_some(), "new values repaint");
    assert!(app.frame(0).is_none(), "idle");
    let deadline = app.next_deadline_ns();
    let reads = |app: &mut App| {
        app.update(|| {
            (
                env.safe_area.get_untracked(),
                env.color_emoji.get_untracked(),
                env.frame_stats.get_untracked(),
                env.system_dark.get_untracked(),
            )
        })
    };
    let before = reads(&mut app);

    app.set_safe_area(area);
    assert!(app.frame(0).is_none(), "the same safe area");
    app.set_color_emoji(true);
    assert!(app.frame(0).is_none(), "the same emoji state");
    app.set_frame_stats("ui 1 ms".to_owned());
    assert!(app.frame(0).is_none(), "the same stats line");
    app.set_system_dark(true);
    assert!(app.frame(0).is_none(), "the same system setting");
    assert_eq!(app.next_deadline_ns(), deadline);
    assert_eq!(reads(&mut app), before);

    // A change of each still repaints.
    app.set_frame_stats("ui 2 ms".to_owned());
    assert!(app.frame(0).is_some(), "a new stats line");
    app.set_color_emoji(false);
    assert!(app.frame(0).is_some(), "a new emoji state");
}

/// The host's word that it drops the copy of a shown secret reaches `Env::secret_copies`, true at
/// start; only a change writes it.
#[test]
fn secret_copies_reach_the_env_once() {
    let (mut app, env) = host_fed_app();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = Rc::clone(&seen);
    app.update(move || {
        crate::effect(move || s.borrow_mut().push(env.secret_copies.get()));
    });
    app.set_secret_copies(false);
    app.set_secret_copies(false);
    assert_eq!(*seen.borrow(), [true, false]);
    assert!(app.frame(0).is_none(), "nothing shown reads it");
}

/// The host's word that its platform shows no caret handle reaches `Env::caret_handle`, true at
/// start; only a change writes it.
#[test]
fn caret_handle_reaches_the_env_once() {
    let (mut app, env) = host_fed_app();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = Rc::clone(&seen);
    app.update(move || {
        crate::effect(move || s.borrow_mut().push(env.caret_handle.get()));
    });
    app.set_caret_handle(false);
    app.set_caret_handle(false);
    assert_eq!(*seen.borrow(), [true, false]);
    assert!(app.frame(0).is_none(), "nothing shown reads it");
}

/// P2 Task 6, fix round 6: the host's power-saving state reaches `Env::power_saving`, false at
/// start; only a change writes it (what reads it runs once per change).
#[test]
fn power_saving_reaches_the_env_and_only_a_change_writes_it() {
    let (mut app, env) = host_fed_app();
    let runs = Rc::new(Cell::new(0));
    let seen = Rc::new(Cell::new(false));
    let (r, s) = (runs.clone(), seen.clone());
    app.update(move || {
        crate::effect(move || {
            s.set(env.power_saving.get());
            r.set(r.get() + 1);
        });
    });
    assert_eq!((runs.get(), seen.get()), (1, false), "false at start");
    app.set_power_saving(true);
    assert_eq!((runs.get(), seen.get()), (2, true));
    app.set_power_saving(true);
    assert_eq!(runs.get(), 2, "the same value writes nothing");
    assert!(app.frame(0).is_none(), "and asks for no frame");
    app.set_power_saving(false);
    assert_eq!((runs.get(), seen.get()), (3, false));
}

/// The host's reduce-motion state reaches `Env::reduce_motion`, false at start; only a change
/// writes it, and it asks for no frame.
#[test]
fn reduce_motion_reaches_env_and_writes_on_change() {
    let (mut app, env) = host_fed_app();
    let runs = Rc::new(Cell::new(0));
    let seen = Rc::new(Cell::new(true));
    let (r, s) = (runs.clone(), seen.clone());
    app.update(move || {
        crate::effect(move || {
            s.set(env.reduce_motion.get());
            r.set(r.get() + 1);
        });
    });
    assert_eq!((runs.get(), seen.get()), (1, false), "false at start");
    app.set_reduce_motion(true);
    assert_eq!((runs.get(), seen.get()), (2, true));
    app.set_reduce_motion(true);
    assert_eq!(runs.get(), 2, "the same value writes nothing");
    assert!(app.frame(0).is_none(), "and asks for no frame");
    app.set_reduce_motion(false);
    assert_eq!((runs.get(), seen.get()), (3, false));
}

mod adjust;
mod arrow_keys;
mod back_targets;
mod bindings;
mod caches;
mod claimed_keys;
mod clear_color;
mod content_inset;
mod continued_layout;
mod darken;
mod deep_tree;
mod density;
mod down_end;
mod first_draws;
mod focus_group;
mod focus_ring;
mod glass;
mod glass_level;
mod glass_material;
mod glass_mix;
mod hit_outset;
mod image;
pub(crate) mod inherited;
mod keyboard_inset;
mod lifecycle;
mod locale;
mod menu_keys;
mod modal;
mod on_top;
mod panics;
mod pointer_buttons;
mod reduce_motion;
mod reveal;
mod scale;
mod scaled_input;
mod shortcut;
mod system_accent;
mod teardown;
mod transform;
mod warnings;
mod window_size;
mod wipe;
