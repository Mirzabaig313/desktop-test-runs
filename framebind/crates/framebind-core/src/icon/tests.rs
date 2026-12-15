use crate::testing;
use std::cell::Cell;
use std::rc::Rc;

use framebind_layout::{Dimension, LayoutStyle, Offsets, Position};
use framebind_render::color::{Rgba, to_linear_premul};
use framebind_text::{AtlasUpload, Font, IconData, TextPainter};

use crate::{App, BuildCx, PaintRect, Signal, Visual, Warning, signal};

const FONT: &[u8] = include_bytes!("../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

const ROOT_BG: Rgba = Rgba(10, 20, 30, 255);
const INK: Rgba = Rgba(255, 255, 255, 255);
const RED: Rgba = Rgba(255, 0, 0, 200);

/// A stroked check mark in a 24 box.
const CHECK: IconData = IconData::new("check", 24.0, &["M20 6 9 17l-5-5"], Some(2.0));

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// An absolutely placed box at `(x, y)` dp.
fn placed_at(x: f32, y: f32) -> Offsets {
    Offsets {
        start: Some(x),
        top: Some(y),
        ..Offsets::default()
    }
}

/// An app whose root (a filled background) holds one icon element of `size` dp at
/// (10, 20) dp in the colour `color` gives, at `scale`.
fn icon_app(scale: f32, size: f32, color: impl Fn() -> Rgba + 'static) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let i = cx.icon(CHECK, size, color);
            cx.bind_layout(i, move || LayoutStyle {
                position: Position::Absolute,
                inset: placed_at(10.0, 20.0),
                width: Dimension::Dp(size),
                height: Dimension::Dp(size),
                ..LayoutStyle::default()
            });
            cx.set_children(root, &[i]);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    app
}

/// The regions queued for the grey atlas, as (w, h).
fn regions(app: &mut App) -> Vec<(u32, u32)> {
    app.text_painter_mut()
        .atlas_mut()
        .take_uploads()
        .into_iter()
        .filter_map(|u| match u {
            AtlasUpload::Region { w, h, .. } => Some((w, h)),
            _ => None,
        })
        .collect()
}

#[test]
fn an_icon_paints_one_tinted_mask_quad() {
    let mut app = icon_app(2.0, 24.0, || RED);
    drop(app.text_painter_mut().atlas_mut().take_uploads());
    let frame = app.frame(0).expect("the first frame");
    let inst = testing::instances(&frame.scene);
    // One glyph-kind quad: the icon's mask, in its colour. The root's background is the
    // clear colour, not a quad.
    assert_eq!(inst.quads.len(), 0);
    assert_eq!(inst.glyphs.len(), 1);
    let g = inst.glyphs[0];
    assert_eq!(
        g.bounds,
        [20.0, 40.0, 48.0, 48.0],
        "24 dp at scale 2, at (10, 20) dp"
    );
    assert_eq!(g.color, to_linear_premul(RED));
    assert_eq!((g.uv[2], g.uv[3]), (48.0, 48.0));
    // Its mask went into the glyph atlas: one 48 px region, no new texture.
    assert_eq!(regions(&mut app), [(48, 48)]);
    assert_eq!(app.take_warnings(), []);
}

#[test]
fn the_tint_follows_a_signal_without_relayout() {
    let tint: Rc<Cell<Option<Signal<Rgba>>>> = Rc::default();
    let t = tint.clone();
    let mut app = App::new(painter(), move || {
        let color = signal(INK);
        t.set(Some(color));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let i = cx.icon(CHECK, 24.0, move || color.get());
            cx.set_children(root, &[i]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let first = app.frame(0).expect("the first frame");
    let before = testing::instances(&first.scene).glyphs;
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].color, to_linear_premul(INK));
    drop(regions(&mut app));
    assert!(app.frame(16).is_none(), "nothing changed: no frame");
    let layouts = app.layout_passes();
    let _ = app.take_accessibility_change();

    let color = tint.get().expect("built");
    app.update(|| color.set(RED));
    let frame = app.frame(32).expect("the new tint repaints");
    let after = testing::instances(&frame.scene).glyphs;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].color, to_linear_premul(RED), "the new tint");
    assert_eq!(after[0].bounds, before[0].bounds);
    assert_eq!(after[0].uv, before[0].uv, "the same mask");
    assert_eq!(app.layout_passes(), layouts, "a repaint, never a relayout");
    assert!(regions(&mut app).is_empty(), "not rasterised again");
    assert!(
        !app.take_accessibility_change(),
        "nothing a screen reader sees changed"
    );
    // Fully transparent: drawn as nothing.
    app.update(|| color.set(Rgba(255, 0, 0, 0)));
    let frame = app.frame(48).expect("repaints");
    assert_eq!(testing::instances(&frame.scene).glyphs.len(), 0);
}

#[test]
fn an_undrawable_icon_raises_one_warning() {
    // 300 dp at scale 2 is a 600 px mask: over a quarter of the 2048 px atlas.
    let tint: Rc<Cell<Option<Signal<Rgba>>>> = Rc::default();
    let t = tint.clone();
    let mut app = App::new(painter(), move || {
        let color = signal(INK);
        t.set(Some(color));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let i = cx.icon(CHECK, 300.0, move || color.get());
            cx.set_children(root, &[i]);
            root
        }
    });
    app.set_viewport(800, 1600, 2.0);
    let frame = app.frame(0).expect("the first frame");
    assert_eq!(
        testing::instances(&frame.scene).glyphs.len(),
        0,
        "nothing drawn"
    );
    assert_eq!(
        app.take_warnings(),
        [Warning {
            kind: "IconTooBig",
            count: 1
        }]
    );
    // Painted again: no second warning.
    let color = tint.get().expect("built");
    app.update(|| color.set(RED));
    assert!(app.frame(16).is_some(), "repainted");
    assert_eq!(app.take_warnings(), []);
    // A malformed icon in a canvas: one warning too.
    let bad = IconData::new(CHECK.name, CHECK.view_box, &["M4 4 L"], CHECK.stroke);
    let mut app = canvas_app(1.0, move |p| {
        p.icon(bad, PaintRect::new(0.0, 0.0, 24.0, 24.0), INK)
    });
    assert!(app.frame(0).is_some());
    assert_eq!(
        app.take_warnings(),
        [Warning {
            kind: "IconMalformed",
            count: 1
        }]
    );
}

/// An app whose root holds one 100 × 50 dp canvas at (10, 20) dp painting with `paint`.
fn canvas_app(scale: f32, paint: impl Fn(&mut crate::Painter<'_>) + 'static) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let style = LayoutStyle {
                position: Position::Absolute,
                inset: placed_at(10.0, 20.0),
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(50.0),
                ..LayoutStyle::default()
            };
            let c = cx.canvas(style, paint);
            cx.set_children(root, &[c]);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    app
}

#[test]
fn canvas_draws_an_icon_in_its_own_dp() {
    let mut app = canvas_app(2.0, |p| {
        p.icon(CHECK, PaintRect::new(4.0, 6.0, 24.0, 24.0), RED);
        // A box wider than tall: the icon is as big as its height, centred across.
        p.icon(CHECK, PaintRect::new(40.0, 0.0, 40.0, 20.0), RED);
        // Faded out, or a box that cannot be drawn: nothing.
        p.icon(
            CHECK,
            PaintRect::new(0.0, 0.0, 24.0, 24.0),
            Rgba(0, 0, 0, 0),
        );
        p.icon(CHECK, PaintRect::new(f32::NAN, 0.0, 24.0, 24.0), RED);
    });
    let frame = app.frame(0).expect("the first frame");
    let glyphs = testing::instances(&frame.scene).glyphs;
    assert_eq!(glyphs.len(), 2);
    // The canvas's origin is (10, 20) dp: (14, 26) dp is (28, 52) px.
    assert_eq!(glyphs[0].bounds, [28.0, 52.0, 48.0, 48.0]);
    assert_eq!(glyphs[1].bounds, [120.0, 40.0, 40.0, 40.0]);
    assert_eq!(glyphs[0].color, to_linear_premul(RED));
    // Clipped to the canvas's box, as everything it draws.
    assert_eq!(glyphs[0].clip, [20.0, 40.0, 200.0, 100.0]);
    assert_eq!(app.take_warnings(), []);
}

#[test]
fn auto_size_layout_keeps_the_icon_size() {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            // Padding only: a 48 dp target around the 24 dp icon.
            let padded = cx.icon(CHECK, 24.0, || INK);
            cx.bind_layout(padded, || LayoutStyle {
                position: Position::Absolute,
                inset: placed_at(0.0, 0.0),
                padding: framebind_layout::Edges::all(12.0),
                ..LayoutStyle::default()
            });
            // A width set: the box is that wide; the height left on auto stays 24 dp.
            let wide = cx.icon(CHECK, 24.0, || INK);
            cx.bind_layout(wide, || LayoutStyle {
                position: Position::Absolute,
                inset: placed_at(100.0, 0.0),
                width: Dimension::Dp(40.0),
                ..LayoutStyle::default()
            });
            cx.set_children(root, &[padded, wide]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let frame = app.frame(0).expect("the first frame");
    let glyphs = testing::instances(&frame.scene).glyphs;
    assert_eq!(glyphs.len(), 2);
    assert_eq!(
        glyphs[0].bounds,
        [12.0, 12.0, 24.0, 24.0],
        "inside the padding"
    );
    assert_eq!(
        glyphs[1].bounds,
        [108.0, 0.0, 24.0, 24.0],
        "a 40 × 24 dp box: the icon as tall, centred across"
    );
}

#[test]
fn icon_has_no_children_and_sits_in_box() {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual::default().background(ROOT_BG));
            let i = cx.icon(CHECK, 24.0, || INK);
            // A 48 dp touch target with 12 dp of padding: the icon stays 24 dp.
            cx.bind_layout(i, || LayoutStyle {
                width: Dimension::Dp(48.0),
                height: Dimension::Dp(48.0),
                padding: framebind_layout::Edges::all(12.0),
                ..LayoutStyle::default()
            });
            let child = cx.element();
            cx.bind_visual(child, || Visual::default().background(RED));
            cx.set_children(i, &[child]);
            cx.set_children(root, &[i]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let frame = app.frame(0).expect("the first frame");
    let inst = testing::instances(&frame.scene);
    // The root's background is the clear colour, not a quad; a kept child would be one.
    assert_eq!(inst.quads.len(), 0, "the child was not kept");
    assert_eq!(inst.glyphs[0].bounds, [12.0, 12.0, 24.0, 24.0]);
}
