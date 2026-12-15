use ttf_parser::colr::{ColorStop, CompositeMode, GradientExtend, Paint, Painter};
use ttf_parser::{GlyphId, OutlineBuilder, RectF, RgbaColor, Transform};

use super::gradient::{ColorLine, Geometry, Gradient};
use super::*;

/// Glyph outlines for tests: glyph `n` is the `n`th list of closed polygons, in font units.
struct Shapes(Vec<Vec<Vec<(f32, f32)>>>);

impl Shapes {
    /// Each glyph one axis-aligned rectangle `(x0, y0, x1, y1)`; glyph 0 has no outline.
    fn rects(rects: &[(f32, f32, f32, f32)]) -> Self {
        let mut glyphs = vec![Vec::new()];
        glyphs.extend(
            rects
                .iter()
                .map(|&(x0, y0, x1, y1)| vec![vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]]),
        );
        Shapes(glyphs)
    }
}

impl GlyphOutlines for Shapes {
    fn outline(&self, glyph: GlyphId, builder: &mut dyn OutlineBuilder) -> bool {
        let Some(contours) = self.0.get(usize::from(glyph.0)) else {
            return false;
        };
        for contour in contours {
            let mut points = contour.iter();
            if let Some(&(x, y)) = points.next() {
                builder.move_to(x, y);
            }
            for &(x, y) in points {
                builder.line_to(x, y);
            }
            builder.close();
        }
        !contours.is_empty()
    }
}

/// One font unit per pixel, y up, the font origin at the bottom-left pixel corner.
fn flip(height: u32) -> Affine {
    Affine {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: -1.0,
        e: 0.0,
        f: height as f32,
    }
}

fn px(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * width + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

fn near(got: [u8; 4], want: [u8; 4], tolerance: u8) -> bool {
    got.iter()
        .zip(want)
        .all(|(&g, w)| g.abs_diff(w) <= tolerance)
}

fn solid(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    Paint::Solid(RgbaColor::new(r, g, b, a))
}

fn stop(offset: f32, r: u8, g: u8, b: u8, a: u8) -> ColorStop {
    ColorStop {
        stop_offset: offset,
        color: RgbaColor::new(r, g, b, a),
    }
}

/// Black at 0 to white at 1, opaque.
fn black_to_white(extend: GradientExtend) -> ColorLine {
    ColorLine::new(
        [stop(0.0, 0, 0, 0, 255), stop(1.0, 255, 255, 255, 255)],
        extend,
    )
}

/// A canvas filled by one gradient (no outline, no clip), as RGBA8.
fn gradient_canvas(w: u32, h: u32, geometry: Geometry, line: ColorLine) -> Vec<u8> {
    let mut r = ColrRaster::new(w, h, flip(h));
    r.paint_gradient(&Gradient { geometry, line });
    r.finish()
}

/// The grey a black-to-white gradient gives at `t` (already extended into 0..=1).
fn grey(t: f32) -> [u8; 4] {
    let v = (t.clamp(0.0, 1.0) * 255.0).round() as u8;
    [v, v, v, 255]
}

/// The font-space centre of pixel `(x, y)` under [`flip`]`(h)`.
fn centre(x: u32, y: u32, h: u32) -> (f32, f32) {
    (x as f32 + 0.5, h as f32 - (y as f32 + 0.5))
}

#[test]
fn solid_square_fills_exact_pixels() {
    let glyphs = Shapes::rects(&[(2.0, 2.0, 6.0, 5.0)]);
    // COLRv0 style: an outline, then a paint of it.
    let mut r = ColrRaster::new(8, 8, flip(8)).with_outlines(&glyphs);
    r.outline_glyph(GlyphId(1));
    r.paint(solid(255, 0, 0, 255));
    let out = r.finish();
    assert_eq!(out.len(), 8 * 8 * 4);
    for y in 0..8 {
        for x in 0..8 {
            // Font y 2..5 is pixel rows 3..6.
            let inside = (2..6).contains(&x) && (3..6).contains(&y);
            let want = if inside { [255, 0, 0, 255] } else { [0; 4] };
            assert_eq!(px(&out, 8, x, y), want, "pixel {x},{y}");
        }
    }
    // COLRv1 style: the outline becomes a clip and the paint fills the clip. The output is
    // premultiplied.
    let mut r = ColrRaster::new(8, 8, flip(8)).with_outlines(&glyphs);
    r.outline_glyph(GlyphId(1));
    r.push_clip();
    r.paint(solid(0, 255, 0, 128));
    r.pop_clip();
    let out = r.finish();
    assert_eq!(px(&out, 8, 2, 3), [0, 128, 0, 128]);
    assert_eq!(px(&out, 8, 5, 5), [0, 128, 0, 128]);
    assert_eq!(px(&out, 8, 6, 5), [0; 4]);
    assert_eq!(px(&out, 8, 2, 2), [0; 4]);
    // A paint with no outline and no clip fills the canvas.
    let mut r = ColrRaster::new(3, 2, flip(2));
    r.paint(solid(10, 20, 30, 255));
    assert!(r.finish().chunks(4).all(|p| p == [10, 20, 30, 255]));
}

#[test]
fn scratch_canvases_and_masks_are_wiped() {
    use crate::atlas::wiped_by;
    let glyphs = Shapes::rects(&[(0.0, 0.0, 2.0, 2.0)]);
    // A 4 x 4 canvas: 16 coverage bytes per mask, 16 x 16 bytes per f32 canvas.
    let (mask, canvas) = (16, 16 * 16);
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
    // The pending outline's commands go (overwritten) once a clip or a paint uses it.
    let outline = |r: &ColrRaster<'_>| r.pending.as_ref().map_or(0, Path::held_bytes);
    r.outline_glyph(GlyphId(1));
    let used = outline(&r);
    assert!(used > 0);
    assert_eq!(wiped_by(|| r.push_clip()), used, "the clip is kept");
    r.push_layer(CompositeMode::SourceOver);
    r.outline_glyph(GlyphId(1));
    let used = outline(&r);
    let wiped = wiped_by(|| r.paint(solid(255, 0, 0, 255)));
    assert_eq!(
        wiped,
        mask + used,
        "the outline and its coverage, once filled"
    );
    assert_eq!(
        wiped_by(|| r.pop_layer()),
        canvas,
        "the layer, once composited"
    );
    assert_eq!(wiped_by(|| r.pop_clip()), mask, "the clip");
    let mut out = Vec::new();
    assert_eq!(wiped_by(|| out = r.finish()), canvas, "the base canvas");
    assert_eq!(
        out.len(),
        4 * 4 * 4,
        "the pixels themselves go to the atlas"
    );
    // Dropped unfinished (a degraded glyph): the open clip and layer go too.
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
    r.outline_glyph(GlyphId(1));
    r.push_clip();
    r.push_layer(CompositeMode::SourceOver);
    assert_eq!(wiped_by(|| drop(r)), mask + 2 * canvas);
}

#[test]
fn transform_translate_scale_rotate_skew_compose() {
    // Affine algebra: `outer.compose(inner)` applies `inner` first.
    let t = Affine::from(Transform::new_translate(3.0, -2.0));
    let s = Affine::from(Transform::new_scale(2.0, 0.5));
    let ts = t.compose(s);
    assert_eq!(ts.apply(1.0, 4.0), (5.0, 0.0));
    assert_eq!(s.compose(t).apply(1.0, 4.0), (8.0, 1.0));
    let rot = Affine::from(Transform::new_rotate(0.5));
    let (x, y) = rot.apply(1.0, 0.0);
    assert!(
        x.abs() < 1e-6 && (y - 1.0).abs() < 1e-6,
        "90° is counter-clockwise"
    );
    let skew = Affine::from(Transform::new_skew(0.25, 0.0));
    let (x, y) = skew.apply(0.0, 2.0);
    assert!(
        (x + 2.0).abs() < 1e-5 && (y - 2.0).abs() < 1e-6,
        "x' = x - tan(45°)·y"
    );
    let m = Affine {
        a: 2.0,
        b: 1.0,
        c: -1.0,
        d: 3.0,
        e: 5.0,
        f: -7.0,
    };
    let inv = m.invert().expect("invertible");
    let (x, y) = inv.apply(m.apply(0.25, -3.0).0, m.apply(0.25, -3.0).1);
    assert!((x - 0.25).abs() < 1e-5 && (y + 3.0).abs() < 1e-5);
    let (x, y) = m.compose(inv).apply(9.0, 4.0);
    assert!((x - 9.0).abs() < 1e-4 && (y - 4.0).abs() < 1e-4);
    assert_eq!(Affine::from(Transform::new_scale(0.0, 1.0)).invert(), None);

    let glyphs = Shapes::rects(&[
        (0.0, 0.0, 2.0, 2.0),
        (8.0, 8.0, 12.0, 10.0),
        (8.0, 0.0, 10.0, 2.0),
    ]);
    // ttf-parser's 90° rotation has cos = -4e-8, not 0: allow one level at the edges.
    let on = |out: &[u8], x, y| px(out, 16, x, y)[3] >= 254;
    let off = |out: &[u8], x, y| px(out, 16, x, y)[3] <= 1;

    // Translate then scale: the inner scale applies first. Font (4..8, 4..8).
    let mut r = ColrRaster::new(16, 16, flip(16)).with_outlines(&glyphs);
    r.push_transform(Transform::new_translate(4.0, 4.0));
    r.push_transform(Transform::new_scale(2.0, 2.0));
    r.outline_glyph(GlyphId(1));
    r.paint(solid(255, 255, 255, 255));
    r.pop_transform();
    r.pop_transform();
    let out = r.finish();
    assert!(on(&out, 4, 8) && on(&out, 7, 11));
    assert!(off(&out, 3, 9) && off(&out, 8, 9) && off(&out, 5, 7) && off(&out, 5, 12));

    // Rotation by 90° about (8, 8), as ttf-parser emits PaintRotateAroundCenter:
    // font (8..12, 8..10) turns into (6..8, 8..12), pixel rows 4..8.
    let mut r = ColrRaster::new(16, 16, flip(16)).with_outlines(&glyphs);
    r.push_transform(Transform::new_translate(8.0, 8.0));
    r.push_transform(Transform::new_rotate(0.5));
    r.push_transform(Transform::new_translate(-8.0, -8.0));
    r.outline_glyph(GlyphId(2));
    r.paint(solid(255, 255, 255, 255));
    for _ in 0..3 {
        r.pop_transform();
    }
    let out = r.finish();
    assert!(on(&out, 6, 4) && on(&out, 7, 7));
    assert!(off(&out, 5, 5) && off(&out, 8, 5) && off(&out, 9, 7) && off(&out, 7, 8));

    // Skew by 45° in x: x' = x - y, so font (8..10, 0..2) leans left. At font y 1..2
    // (pixel row 14) it spans x 6..9 at the least, 7..8 always.
    let mut r = ColrRaster::new(16, 16, flip(16)).with_outlines(&glyphs);
    r.push_transform(Transform::new_skew(0.25, 0.0));
    r.outline_glyph(GlyphId(3));
    r.paint(solid(255, 255, 255, 255));
    r.pop_transform();
    let out = r.finish();
    assert!(on(&out, 7, 14));
    assert!(off(&out, 9, 14) && off(&out, 5, 14));

    // After the pops the transform is the plain font-to-pixel one again.
    let mut r = ColrRaster::new(16, 16, flip(16)).with_outlines(&glyphs);
    r.push_transform(Transform::new_scale(4.0, 4.0));
    r.pop_transform();
    r.outline_glyph(GlyphId(1));
    r.paint(solid(255, 255, 255, 255));
    let out = r.finish();
    assert!(on(&out, 1, 15) && off(&out, 2, 15) && off(&out, 1, 13));
}

#[test]
fn y_axis_is_flipped() {
    // The upper half in font units (y up) is the top rows in pixels (y down).
    let glyphs = Shapes::rects(&[(0.0, 2.0, 4.0, 4.0)]);
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
    r.outline_glyph(GlyphId(1));
    r.paint(solid(0, 0, 255, 255));
    let out = r.finish();
    for x in 0..4 {
        assert_eq!(px(&out, 4, x, 0), [0, 0, 255, 255]);
        assert_eq!(px(&out, 4, x, 1), [0, 0, 255, 255]);
        assert_eq!(px(&out, 4, x, 2), [0; 4]);
        assert_eq!(px(&out, 4, x, 3), [0; 4]);
    }
}

#[test]
fn linear_gradient_p2_rotation_rule() {
    // p0p2 at 45°: colors are constant along lines parallel to it, and p1 is projected
    // onto the perpendicular through p0, at (2, -2). So t = (x - y) / 4, not x / 4.
    let geometry = Geometry::Linear {
        p0: (0.0, 0.0),
        p1: (4.0, 0.0),
        p2: (4.0, 4.0),
    };
    let out = gradient_canvas(8, 8, geometry, black_to_white(GradientExtend::Pad));
    for y in 0..8 {
        for x in 0..8 {
            let (fx, fy) = centre(x, y, 8);
            let want = grey((fx - fy) / 4.0);
            assert!(
                near(px(&out, 8, x, y), want, 1),
                "pixel {x},{y}: {:?} vs {want:?}",
                px(&out, 8, x, y)
            );
        }
    }
    // Ill-formed: p0 = p1, p0 = p2, or p1 on the line p0p2. Nothing is drawn.
    for (p1, p2) in [
        ((0.0, 0.0), (4.0, 4.0)),
        ((4.0, 0.0), (0.0, 0.0)),
        ((2.0, 2.0), (4.0, 4.0)),
    ] {
        let geometry = Geometry::Linear {
            p0: (0.0, 0.0),
            p1,
            p2,
        };
        let out = gradient_canvas(4, 4, geometry, black_to_white(GradientExtend::Pad));
        assert!(out.iter().all(|&b| b == 0), "{p1:?} {p2:?}");
    }
}

#[test]
fn linear_extend_pad_repeat_reflect() {
    // p0p2 vertical, so p1 needs no projection: t = x / 4 at pixel centres.
    let geometry = Geometry::Linear {
        p0: (0.0, 0.0),
        p1: (4.0, 0.0),
        p2: (0.0, 4.0),
    };
    type Expected = fn(f32) -> f32;
    let cases: [(GradientExtend, Expected); 3] = [
        (GradientExtend::Pad, |t| t.clamp(0.0, 1.0)),
        (GradientExtend::Repeat, |t| t - t.floor()),
        (GradientExtend::Reflect, |t| {
            let m = t.rem_euclid(2.0);
            if m > 1.0 { 2.0 - m } else { m }
        }),
    ];
    for (extend, f) in cases {
        let out = gradient_canvas(16, 1, geometry, black_to_white(extend));
        for x in 0..16 {
            let t = (x as f32 + 0.5) / 4.0;
            let want = grey(f(t));
            assert!(
                near(px(&out, 16, x, 0), want, 1),
                "{extend:?} x {x}: {:?} vs {want:?}",
                px(&out, 16, x, 0)
            );
        }
    }
    // Negative t too: p0 at the right edge, p1 to its left.
    let geometry = Geometry::Linear {
        p0: (16.0, 0.0),
        p1: (12.0, 0.0),
        p2: (16.0, 4.0),
    };
    let out = gradient_canvas(16, 1, geometry, black_to_white(GradientExtend::Repeat));
    for x in 0..16 {
        let t = (16.0 - (x as f32 + 0.5)) / 4.0;
        assert!(near(px(&out, 16, x, 0), grey(t - t.floor()), 1), "x {x}");
    }
}

/// The largest t with |p - c(t)| = r(t) and r(t) >= 0, found by scanning and bisection
/// (independent of the closed form under test).
fn radial_t(p: (f32, f32), c0: (f32, f32), r0: f32, c1: (f32, f32), r1: f32) -> Option<f32> {
    let f = |t: f64| {
        let cx = f64::from(c0.0) + t * f64::from(c1.0 - c0.0);
        let cy = f64::from(c0.1) + t * f64::from(c1.1 - c0.1);
        let r = f64::from(r0) + t * f64::from(r1 - r0);
        (
            ((f64::from(p.0) - cx).powi(2) + (f64::from(p.1) - cy).powi(2)).sqrt() - r,
            r,
        )
    };
    let step = 4e-3;
    let mut t = 20.0;
    let (mut a, mut ra) = f(t);
    while t > -20.0 {
        let (b, rb) = f(t - step);
        if (a <= 0.0) != (b <= 0.0) && (ra >= 0.0 || rb >= 0.0) {
            let (mut hi, mut lo) = (t, t - step);
            for _ in 0..60 {
                let mid = (hi + lo) / 2.0;
                if (f(mid).0 <= 0.0) == (a <= 0.0) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            let root = (hi + lo) / 2.0;
            if f(root).1 >= -1e-9 {
                return Some(root as f32);
            }
        }
        (a, ra) = (b, rb);
        t -= step;
    }
    None
}

#[test]
fn radial_two_circle_including_contained_and_r0_zero() {
    let cases = [
        // r0 = 0 at the shared centre: t is the distance over r1.
        ((8.0, 8.0), 0.0, (8.0, 8.0), 8.0),
        // A focal point inside the end circle (r0 = 0, off-centre).
        ((10.0, 8.0), 0.0, (8.0, 8.0), 7.0),
        // The start circle inside the end circle.
        ((9.0, 7.0), 2.0, (8.0, 8.0), 7.0),
        // The end circle inside the start circle (t grows inwards).
        ((8.0, 8.0), 7.0, (9.0, 9.0), 1.0),
        // Neither inside the other: a cone, with nothing outside it.
        ((4.0, 8.0), 1.0, (12.0, 8.0), 2.0),
    ];
    for (c0, r0, c1, r1) in cases {
        let geometry = Geometry::Radial { c0, r0, c1, r1 };
        let out = gradient_canvas(16, 16, geometry, black_to_white(GradientExtend::Pad));
        let mut empty = 0;
        for y in 0..16 {
            for x in 0..16 {
                let got = px(&out, 16, x, y);
                match radial_t(centre(x, y, 16), c0, r0, c1, r1) {
                    Some(t) => assert!(
                        near(got, grey(t), 2),
                        "{c0:?} {r0} {c1:?} {r1} at {x},{y}: {got:?} vs t {t}"
                    ),
                    None => {
                        empty += 1;
                        assert_eq!(got, [0; 4], "{c0:?} {r0} {c1:?} {r1} at {x},{y}");
                    }
                }
            }
        }
        let cone = r0 == 1.0;
        assert_eq!(empty > 0, cone, "only the cone leaves pixels unpainted");
    }
    // Repeat extends t beyond the end circle.
    let geometry = Geometry::Radial {
        c0: (8.0, 8.0),
        r0: 0.0,
        c1: (8.0, 8.0),
        r1: 4.0,
    };
    let out = gradient_canvas(16, 16, geometry, black_to_white(GradientExtend::Repeat));
    let (fx, fy) = centre(14, 8, 16);
    let t = ((fx - 8.0).hypot(fy - 8.0)) / 4.0;
    assert!(near(px(&out, 16, 14, 8), grey(t - t.floor()), 2));
    // Degenerate: equal circles, or both radii zero. Nothing is drawn.
    for (c1, r0, r1) in [((8.0, 8.0), 3.0, 3.0), ((12.0, 8.0), 0.0, 0.0)] {
        let geometry = Geometry::Radial {
            c0: (8.0, 8.0),
            r0,
            c1,
            r1,
        };
        let out = gradient_canvas(16, 16, geometry, black_to_white(GradientExtend::Pad));
        assert!(out.iter().all(|&b| b == 0));
    }
}

#[test]
fn sweep_counter_clockwise_in_font_space() {
    let geometry = Geometry::Sweep {
        center: (8.0, 8.0),
        start: 0.0,
        end: 360.0,
    };
    let out = gradient_canvas(16, 16, geometry, black_to_white(GradientExtend::Pad));
    let angle_t = |x, y| {
        let (fx, fy) = centre(x, y, 16);
        (fy - 8.0).atan2(fx - 8.0).to_degrees().rem_euclid(360.0) / 360.0
    };
    for y in 0..16 {
        for x in 0..16 {
            assert!(near(px(&out, 16, x, y), grey(angle_t(x, y)), 1), "{x},{y}");
        }
    }
    // Up and to the right on screen is a small angle (counter-clockwise from +x in font
    // space); down and to the right is close to 360°.
    assert!(px(&out, 16, 12, 6)[0] < 40);
    assert!(px(&out, 16, 12, 9)[0] > 215);

    // Start larger than end: the color line runs clockwise. 90° → 0°: at 45°, t = 0.5.
    let geometry = Geometry::Sweep {
        center: (8.0, 8.0),
        start: 90.0,
        end: 0.0,
    };
    let out = gradient_canvas(16, 16, geometry, black_to_white(GradientExtend::Pad));
    assert!(near(px(&out, 16, 11, 4), grey(0.5), 1));
    // Pad: straight down (about 274°) is t = (274 - 90) / (0 - 90) < 0, the start color.
    assert!(near(px(&out, 16, 8, 14), grey(0.0), 1));

    // ttf-parser hands over the stored F2DOT14 value; the angle has a bias of 1.0.
    assert_eq!(sweep_degrees(-1.0), 0.0);
    assert_eq!(sweep_degrees(0.0), 180.0);
    assert_eq!(sweep_degrees(0.25), 225.0);
    assert_eq!(sweep_degrees(1.0), 360.0);

    // Equal angles with repeat or reflect are ill-formed: nothing is drawn.
    for extend in [GradientExtend::Repeat, GradientExtend::Reflect] {
        let geometry = Geometry::Sweep {
            center: (8.0, 8.0),
            start: 90.0,
            end: 90.0,
        };
        assert!(
            gradient_canvas(16, 16, geometry, black_to_white(extend))
                .iter()
                .all(|&b| b == 0)
        );
    }
    // With pad: the start color below that angle, the end color at and above it.
    let geometry = Geometry::Sweep {
        center: (8.0, 8.0),
        start: 90.0,
        end: 90.0,
    };
    let out = gradient_canvas(16, 16, geometry, black_to_white(GradientExtend::Pad));
    assert_eq!(px(&out, 16, 12, 6), [0, 0, 0, 255]);
    assert_eq!(px(&out, 16, 4, 6), [255, 255, 255, 255]);
}

#[test]
fn stops_with_equal_offsets_and_outside_unit_range() {
    // t = (x + 0.5) / 4 across a 16 px row.
    let geometry = Geometry::Linear {
        p0: (0.0, 0.0),
        p1: (4.0, 0.0),
        p2: (0.0, 4.0),
    };
    let red = (255, 0, 0, 255);
    let green = (0, 255, 0, 255);
    let blue = (0, 0, 255, 255);
    let s = |o: f32, (r, g, b, a): (u8, u8, u8, u8)| stop(o, r, g, b, a);
    // Unsorted input; three stops at 0.5: the first applies below 0.5, the last at and
    // above it, the middle one never.
    let line = ColorLine::new(
        [
            s(1.0, blue),
            s(0.0, red),
            s(0.5, red),
            s(0.5, green),
            s(0.5, blue),
        ],
        GradientExtend::Pad,
    );
    let out = gradient_canvas(16, 1, geometry, line);
    assert_eq!(px(&out, 16, 1, 0), [255, 0, 0, 255], "t 0.375");
    assert_eq!(px(&out, 16, 2, 0), [0, 0, 255, 255], "t 0.625");
    assert!(
        out.chunks(4).all(|p| p[1] == 0),
        "the middle stop is ignored"
    );

    // Stops at -1 and 2: t in -1..2 interpolates; outside it the extend mode applies to
    // that interval (period 3).
    let bw = |extend| {
        ColorLine::new(
            [stop(-1.0, 0, 0, 0, 255), stop(2.0, 255, 255, 255, 255)],
            extend,
        )
    };
    let out = gradient_canvas(16, 1, geometry, bw(GradientExtend::Pad));
    assert!(near(px(&out, 16, 1, 0), grey((0.375 + 1.0) / 3.0), 1));
    assert!(near(px(&out, 16, 6, 0), grey((1.625 + 1.0) / 3.0), 1));
    assert_eq!(px(&out, 16, 12, 0), [255, 255, 255, 255], "t 3.125 pads");
    let out = gradient_canvas(16, 1, geometry, bw(GradientExtend::Repeat));
    assert!(
        near(px(&out, 16, 15, 0), grey(1.875 / 3.0), 1),
        "t 3.875 is 0.875 a period on"
    );
    let out = gradient_canvas(16, 1, geometry, bw(GradientExtend::Reflect));
    assert!(
        near(px(&out, 16, 15, 0), grey(1.0 - 1.875 / 3.0), 1),
        "reflected"
    );

    // All stops at one offset: pad splits there; repeat and reflect draw nothing.
    let split = |extend| ColorLine::new([s(0.5, red), s(0.5, blue)], extend);
    let out = gradient_canvas(16, 1, geometry, split(GradientExtend::Pad));
    assert_eq!(px(&out, 16, 1, 0), [255, 0, 0, 255]);
    assert_eq!(px(&out, 16, 2, 0), [0, 0, 255, 255]);
    assert!(
        gradient_canvas(16, 1, geometry, split(GradientExtend::Repeat))
            .iter()
            .all(|&b| b == 0)
    );

    // One stop is a solid color; no stops paint nothing.
    let out = gradient_canvas(
        16,
        1,
        geometry,
        ColorLine::new([s(0.3, green)], GradientExtend::Repeat),
    );
    assert!(out.chunks(4).all(|p| p == [0, 255, 0, 255]));
    let out = gradient_canvas(16, 1, geometry, ColorLine::new([], GradientExtend::Pad));
    assert!(out.iter().all(|&b| b == 0));

    // Interpolation is in premultiplied color: from opaque red to transparent, the color
    // does not darken towards black, it only fades.
    let fade = ColorLine::new([s(0.0, red), stop(1.0, 0, 0, 255, 0)], GradientExtend::Pad);
    let out = gradient_canvas(16, 1, geometry, fade);
    let mid = px(&out, 16, 1, 0); // t 0.375
    assert!(near(mid, [159, 0, 0, 159], 1), "{mid:?}");
}

#[test]
fn clip_glyph_and_clip_box_intersect() {
    let glyphs = Shapes::rects(&[(0.0, 0.0, 10.0, 16.0), (6.0, 0.0, 16.0, 16.0)]);
    let mut r = ColrRaster::new(16, 16, flip(16)).with_outlines(&glyphs);
    r.push_clip_box(RectF {
        x_min: 0.0,
        y_min: 4.0,
        x_max: 16.0,
        y_max: 12.0,
    });
    r.outline_glyph(GlyphId(1));
    r.push_clip();
    r.outline_glyph(GlyphId(2));
    r.push_clip();
    r.paint(solid(255, 0, 0, 255));
    r.pop_clip();
    // The inner outline was used up by its clip: this fills glyph 1 within the box.
    r.paint(solid(0, 255, 0, 255));
    r.pop_clip();
    r.pop_clip();
    // No clips left: this fills everything that is still empty (below the others).
    r.push_layer(CompositeMode::DestinationOver);
    r.paint(solid(0, 0, 255, 255));
    r.pop_layer();
    let out = r.finish();
    for y in 0..16 {
        for x in 0..16 {
            let in_box = (4..12).contains(&y);
            let want = if in_box && x < 10 {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            assert_eq!(px(&out, 16, x, y), want, "{x},{y}");
        }
    }

    // The red paint is clipped by both glyphs and the box.
    let mut r = ColrRaster::new(16, 16, flip(16)).with_outlines(&glyphs);
    r.push_clip_box(RectF {
        x_min: 0.0,
        y_min: 4.0,
        x_max: 16.0,
        y_max: 12.0,
    });
    r.outline_glyph(GlyphId(1));
    r.push_clip();
    r.outline_glyph(GlyphId(2));
    r.push_clip();
    r.paint(solid(255, 0, 0, 255));
    let out = r.finish();
    for y in 0..16 {
        for x in 0..16 {
            let inside = (6..10).contains(&x) && (4..12).contains(&y);
            assert_eq!(px(&out, 16, x, y)[3] == 255, inside, "{x},{y}");
            assert_eq!(px(&out, 16, x, y)[3] == 0, !inside, "{x},{y}");
        }
    }

    // A clip pushed inside a layer is popped before the layer composites, and the layer's
    // content keeps its clip.
    let mut r = ColrRaster::new(16, 16, flip(16)).with_outlines(&glyphs);
    r.push_layer(CompositeMode::SourceOver);
    r.outline_glyph(GlyphId(1));
    r.push_clip();
    r.paint(solid(255, 255, 255, 255));
    r.pop_clip();
    r.pop_layer();
    let out = r.finish();
    assert_eq!(px(&out, 16, 9, 0), [255; 4]);
    assert_eq!(px(&out, 16, 10, 0), [0; 4]);
}

#[test]
fn layers_composite_with_every_mode() {
    // Source (204, 102, 51) at alpha 153 onto backdrop (51, 179, 230) at alpha 128, both
    // straight sRGB. Expected premultiplied RGBA8 values computed separately from the W3C
    // Compositing and Blending Level 1 formulas (in f64, rounded).
    let expected = [
        (CompositeMode::Clear, [0, 0, 0, 0]),
        (CompositeMode::Source, [122, 61, 31, 153]),
        (CompositeMode::Destination, [26, 90, 115, 128]),
        (CompositeMode::SourceOver, [133, 97, 77, 204]),
        (CompositeMode::DestinationOver, [87, 120, 131, 204]),
        (CompositeMode::SourceIn, [61, 31, 15, 77]),
        (CompositeMode::DestinationIn, [15, 54, 69, 77]),
        (CompositeMode::SourceOut, [61, 30, 15, 76]),
        (CompositeMode::DestinationOut, [10, 36, 46, 51]),
        (CompositeMode::SourceAtop, [72, 67, 62, 128]),
        (CompositeMode::DestinationAtop, [76, 84, 85, 153]),
        (CompositeMode::Xor, [71, 66, 61, 127]),
        (CompositeMode::Plus, [148, 151, 146, 255]),
        (CompositeMode::Screen, [136, 129, 132, 204]),
        (CompositeMode::Overlay, [96, 116, 126, 204]),
        (CompositeMode::Darken, [87, 97, 77, 204]),
        (CompositeMode::Lighten, [133, 120, 131, 204]),
        (CompositeMode::ColorDodge, [148, 143, 138, 204]),
        (CompositeMode::ColorBurn, [71, 86, 101, 204]),
        (CompositeMode::HardLight, [123, 110, 89, 204]),
        (CompositeMode::SoftLight, [98, 117, 127, 204]),
        (CompositeMode::Difference, [117, 90, 115, 204]),
        (CompositeMode::Exclusion, [123, 108, 118, 204]),
        (CompositeMode::Multiply, [83, 88, 75, 204]),
        (CompositeMode::Hue, [142, 102, 79, 204]),
        (CompositeMode::Saturation, [91, 119, 127, 204]),
        (CompositeMode::Color, [138, 103, 83, 204]),
        (CompositeMode::Luminosity, [81, 115, 125, 204]),
    ];
    assert_eq!(expected.len(), 28);
    let glyphs = Shapes::rects(&[(0.0, 0.0, 2.0, 2.0)]);
    for (mode, want) in expected {
        // What ttf-parser emits for PaintGlyph(PaintComposite(source, mode, backdrop)).
        let mut r = ColrRaster::new(2, 2, flip(2)).with_outlines(&glyphs);
        r.outline_glyph(GlyphId(1));
        r.push_clip();
        r.push_layer(CompositeMode::SourceOver);
        r.paint(solid(51, 179, 230, 128));
        r.push_layer(mode);
        r.paint(solid(204, 102, 51, 153));
        r.pop_layer();
        r.pop_layer();
        r.pop_clip();
        let out = r.finish();
        for p in out.chunks(4) {
            let got = [p[0], p[1], p[2], p[3]];
            assert!(near(got, want, 1), "{mode:?}: {got:?} vs {want:?}");
        }
    }
}

#[test]
fn antialiased_edges_partial_coverage() {
    let glyphs = Shapes::rects(&[(0.0, 0.0, 2.5, 4.0), (0.0, 0.0, 4.0, 2.5)]);
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
    r.outline_glyph(GlyphId(1));
    r.paint(solid(255, 255, 255, 255));
    let out = r.finish();
    assert_eq!(px(&out, 4, 1, 0), [255; 4]);
    assert!(
        near(px(&out, 4, 2, 0), [128; 4], 1),
        "{:?}",
        px(&out, 4, 2, 0)
    );
    assert_eq!(px(&out, 4, 3, 0), [0; 4]);

    // Coverage multiplies: half a clip edge times half an outline edge is a quarter.
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
    r.outline_glyph(GlyphId(1));
    r.push_clip();
    r.outline_glyph(GlyphId(2));
    r.paint(solid(255, 255, 255, 255));
    r.pop_clip();
    let out = r.finish();
    // Pixel (2, 1) is font x 2..3, y 2..3: half inside each rectangle.
    assert!(
        near(px(&out, 4, 2, 1), [64; 4], 1),
        "{:?}",
        px(&out, 4, 2, 1)
    );
    assert!(near(px(&out, 4, 1, 1), [128; 4], 1));
    assert!(near(px(&out, 4, 2, 2), [128; 4], 1));
    assert_eq!(px(&out, 4, 1, 2), [255; 4]);

    // A diagonal edge gives graded coverage.
    let tri = Shapes(vec![
        Vec::new(),
        vec![vec![(0.0, 0.0), (8.0, 0.0), (0.0, 8.0)]],
    ]);
    let mut r = ColrRaster::new(8, 8, flip(8)).with_outlines(&tri);
    r.outline_glyph(GlyphId(1));
    r.paint(solid(255, 255, 255, 255));
    let out = r.finish();
    // On the diagonal each pixel is half covered.
    for x in 0..8 {
        assert!(
            near(px(&out, 8, x, x), [128; 4], 2),
            "{x}: {:?}",
            px(&out, 8, x, x)
        );
    }
}

#[test]
fn nan_and_huge_inputs_never_panic() {
    let glyphs = Shapes::rects(&[(0.0, 0.0, 8.0, 8.0), (-1e30, -1e30, 1e30, 1e30)]);
    let nan_glyph = Shapes(vec![
        Vec::new(),
        vec![vec![(0.0, 0.0), (f32::NAN, 3.0), (0.0, 8.0)]],
    ]);
    let white = || solid(255, 255, 255, 255);
    let filled = |out: &[u8]| out.chunks(4).filter(|p| p[3] > 0).count();

    // A NaN in the font-to-pixel transform: nothing can be placed, nothing is drawn.
    let mut bad = flip(8);
    bad.a = f32::NAN;
    let mut r = ColrRaster::new(8, 8, bad).with_outlines(&glyphs);
    r.outline_glyph(GlyphId(1));
    r.paint(white());
    r.paint_gradient(&Gradient {
        geometry: Geometry::Sweep {
            center: (4.0, 4.0),
            start: 0.0,
            end: 360.0,
        },
        line: black_to_white(GradientExtend::Pad),
    });
    assert_eq!(filled(&r.finish()), 0);

    // NaN and infinite transforms are skipped with their pops, and draw nothing inside.
    for t in [
        Transform::new(f32::NAN, 0.0, 0.0, 1.0, 0.0, 0.0),
        Transform::new(f32::INFINITY, 0.0, 0.0, 1.0, 0.0, 0.0),
        Transform::new(1e30, 0.0, 0.0, 1e30, 0.0, 0.0),
    ] {
        let mut r = ColrRaster::new(8, 8, flip(8)).with_outlines(&glyphs);
        r.push_transform(Transform::new_scale(1e20, 1e20));
        r.push_transform(t);
        r.outline_glyph(GlyphId(1));
        r.paint(white());
        r.pop_transform();
        r.pop_transform();
        r.outline_glyph(GlyphId(1));
        r.paint(solid(255, 0, 0, 255));
        let out = r.finish();
        assert!(out.chunks(4).all(|p| p == [255, 0, 0, 255]), "{t:?}");
    }

    // Huge but finite geometry: a rectangle far larger than the canvas covers it.
    let mut r = ColrRaster::new(8, 8, flip(8)).with_outlines(&glyphs);
    r.outline_glyph(GlyphId(2));
    r.paint(white());
    assert_eq!(filled(&r.finish()), 64);
    let mut r = ColrRaster::new(8, 8, flip(8)).with_outlines(&glyphs);
    r.push_transform(Transform::new_scale(32767.0, 32767.0));
    r.push_transform(Transform::new_scale(32767.0, 32767.0));
    r.outline_glyph(GlyphId(1));
    r.push_clip();
    r.paint(white());
    r.pop_clip();
    r.pop_transform();
    r.pop_transform();
    let _ = r.finish();

    // An outline with a NaN point fills nothing, as a clip too.
    let mut r = ColrRaster::new(8, 8, flip(8)).with_outlines(&nan_glyph);
    r.outline_glyph(GlyphId(1));
    r.paint(white());
    r.outline_glyph(GlyphId(1));
    r.push_clip();
    r.paint(white());
    r.pop_clip();
    // Glyphs with no outline, or unknown, likewise.
    r.outline_glyph(GlyphId(0));
    r.paint(white());
    r.outline_glyph(GlyphId(500));
    r.push_clip();
    r.paint(white());
    r.pop_clip();
    assert_eq!(filled(&r.finish()), 0);

    // NaN and infinite clip boxes.
    let mut r = ColrRaster::new(8, 8, flip(8));
    r.push_clip_box(RectF {
        x_min: f32::NAN,
        y_min: 0.0,
        x_max: 4.0,
        y_max: 4.0,
    });
    r.paint(white());
    r.pop_clip();
    r.push_clip_box(RectF {
        x_min: f32::NEG_INFINITY,
        y_min: 0.0,
        x_max: f32::INFINITY,
        y_max: 4.0,
    });
    r.paint(white());
    r.pop_clip();
    assert_eq!(filled(&r.finish()), 0);

    // NaN and huge gradient geometry.
    for geometry in [
        Geometry::Linear {
            p0: (f32::NAN, 0.0),
            p1: (4.0, 0.0),
            p2: (0.0, 4.0),
        },
        Geometry::Linear {
            p0: (0.0, 0.0),
            p1: (1e-30, 0.0),
            p2: (0.0, 1e30),
        },
        Geometry::Radial {
            c0: (0.0, 0.0),
            r0: f32::INFINITY,
            c1: (1.0, 1.0),
            r1: 2.0,
        },
        Geometry::Radial {
            c0: (4.0, 4.0),
            r0: 0.0,
            c1: (4.0, 4.0),
            r1: 1e30,
        },
        Geometry::Sweep {
            center: (4.0, 4.0),
            start: f32::NAN,
            end: 360.0,
        },
        Geometry::Sweep {
            center: (4.0, 4.0),
            start: -1e30,
            end: 1e30,
        },
    ] {
        for extend in [
            GradientExtend::Pad,
            GradientExtend::Repeat,
            GradientExtend::Reflect,
        ] {
            let _ = gradient_canvas(8, 8, geometry, black_to_white(extend));
        }
    }
    let huge_stops = ColorLine::new(
        [stop(-1e30, 0, 0, 0, 255), stop(1e30, 255, 255, 255, 255)],
        GradientExtend::Repeat,
    );
    let geometry = Geometry::Linear {
        p0: (0.0, 0.0),
        p1: (4.0, 0.0),
        p2: (0.0, 4.0),
    };
    let _ = gradient_canvas(8, 8, geometry, huge_stops);
    let nan_stops = ColorLine::new(
        [stop(f32::NAN, 0, 0, 0, 255), stop(1.0, 255, 255, 255, 255)],
        GradientExtend::Pad,
    );
    assert_eq!(filled(&gradient_canvas(8, 8, geometry, nan_stops)), 0);

    // Zero-size and oversized canvases are no-ops with an empty result.
    for (w, h) in [
        (0, 8),
        (8, 0),
        (0, 0),
        (MAX_SIDE + 1, 4),
        (100_000, 100_000),
    ] {
        let mut r = ColrRaster::new(w, h, flip(h)).with_outlines(&glyphs);
        r.outline_glyph(GlyphId(1));
        r.push_clip();
        r.push_layer(CompositeMode::Xor);
        r.paint(white());
        r.pop_layer();
        r.pop_clip();
        assert!(r.finish().is_empty(), "{w}x{h}");
    }

    // Pops with nothing pushed, and pushes never popped.
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
    r.pop_clip();
    r.pop_layer();
    r.pop_transform();
    r.paint(solid(0, 0, 255, 255));
    r.push_layer(CompositeMode::Source);
    r.paint(solid(255, 0, 0, 128));
    let out = r.finish();
    assert!(
        out.chunks(4).all(|p| p == [128, 0, 0, 128]),
        "open layers composite at finish"
    );
}

#[test]
fn painter_calls_past_the_budget_are_ignored() {
    let mut r = ColrRaster::new(4, 4, flip(4));
    for _ in 0..MAX_PAINT_CALLS / 2 {
        r.push_transform(Transform::default());
        r.pop_transform();
    }
    assert!(!r.degraded());
    r.paint(solid(255, 0, 0, 255));
    assert!(r.degraded(), "over the budget");
    assert!(r.finish().iter().all(|&b| b == 0), "nothing painted");
}

#[test]
fn deep_nesting_is_capped() {
    let glyphs = Shapes::rects(&[(0.0, 0.0, 4.0, 4.0)]);
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
    for _ in 0..1000 {
        r.push_layer(CompositeMode::SourceOver);
        r.outline_glyph(GlyphId(1));
        r.push_clip();
        r.push_transform(Transform::new_translate(0.0, 0.0));
    }
    assert!(r.layers.len() <= MAX_DEPTH, "{}", r.layers.len());
    assert!(r.clips.len() <= MAX_DEPTH);
    assert!(r.transforms.len() <= MAX_DEPTH + 1);
    // Below the cap nothing is drawn (the graph is too deep to trust).
    r.paint(solid(255, 0, 0, 255));
    for _ in 0..1000 {
        r.pop_transform();
        r.pop_clip();
        r.pop_layer();
    }
    assert!(r.layers.is_empty() && r.clips.is_empty() && r.transforms.len() == 1);
    // Balanced again: drawing works.
    r.paint(solid(0, 255, 0, 255));
    let out = r.finish();
    assert!(out.chunks(4).all(|p| p == [0, 255, 0, 255]));

    // The offscreen memory is bounded as well as the depth: at the largest canvas only a
    // few layers fit the budget.
    let mut r = ColrRaster::new(MAX_SIDE, MAX_SIDE, flip(MAX_SIDE));
    for _ in 0..MAX_DEPTH {
        r.push_layer(CompositeMode::SourceOver);
    }
    assert!(r.layers.len() < MAX_DEPTH);
    assert!(r.stack_bytes() <= MAX_STACK_BYTES);
}

#[test]
fn pushes_nested_in_an_ignored_push_stay_ignored() {
    let glyphs = Shapes::rects(&[(0.0, 0.0, 4.0, 4.0)]);
    let red = || solid(255, 0, 0, 255);
    // Transform: the translate nested in a NaN transform is ignored too, so the paint
    // after its pop is still inside the NaN subtree.
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
    r.push_transform(Transform::new(f32::NAN, 0.0, 0.0, 1.0, 0.0, 0.0));
    r.push_transform(Transform::new_translate(1.0, 0.0));
    r.paint(red());
    r.pop_transform();
    r.paint(red());
    r.pop_transform();
    assert!(r.finish().iter().all(|&b| b == 0), "transform");

    // Clip: a layer nested under a clip past the depth cap is ignored too, so its Clear
    // never reaches the canvas.
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
    r.paint(solid(0, 0, 255, 255));
    for _ in 0..=MAX_DEPTH {
        r.outline_glyph(GlyphId(1));
        r.push_clip();
    }
    r.push_layer(CompositeMode::Clear);
    r.paint(red());
    r.pop_layer();
    r.paint(red());
    for _ in 0..=MAX_DEPTH {
        r.pop_clip();
    }
    assert!(r.finish().chunks(4).all(|p| p == [0, 0, 255, 255]), "clip");

    // Layer: past the depth cap, nested layers and the paints between their pops are
    // ignored with it.
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
    for _ in 0..=MAX_DEPTH {
        r.push_layer(CompositeMode::SourceOver);
    }
    r.push_layer(CompositeMode::SourceOver);
    r.paint(red());
    r.pop_layer();
    r.paint(red());
    for _ in 0..=MAX_DEPTH {
        r.pop_layer();
    }
    assert!(r.finish().iter().all(|&b| b == 0), "layer");
}

#[test]
fn degraded_reports_what_could_not_be_drawn() {
    let glyphs = Shapes::rects(&[(0.0, 0.0, 4.0, 4.0)]);
    let nan_glyph = Shapes(vec![
        Vec::new(),
        vec![vec![(0.0, 0.0), (f32::NAN, 3.0), (0.0, 4.0)]],
    ]);
    let red = || solid(255, 0, 0, 255);
    // A faithful draw is not degraded, even with a gradient the spec says not to draw.
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
    r.outline_glyph(GlyphId(1));
    r.push_clip();
    r.paint(red());
    r.paint_gradient(&Gradient {
        geometry: Geometry::Linear {
            p0: (0.0, 0.0),
            p1: (0.0, 0.0),
            p2: (0.0, 4.0),
        },
        line: black_to_white(GradientExtend::Pad),
    });
    r.pop_clip();
    assert!(!r.degraded());

    type Step = fn(&mut ColrRaster<'_>);
    let cases: [(&str, Step); 7] = [
        ("non-finite transform", |r| {
            r.push_transform(Transform::new(f32::INFINITY, 0.0, 0.0, 1.0, 0.0, 0.0));
            r.pop_transform();
        }),
        ("layer depth cap", |r| {
            for _ in 0..=MAX_DEPTH {
                r.push_layer(CompositeMode::SourceOver);
            }
        }),
        ("clip depth cap", |r| {
            for _ in 0..=MAX_DEPTH {
                r.push_clip_box(RectF {
                    x_min: 0.0,
                    y_min: 0.0,
                    x_max: 4.0,
                    y_max: 4.0,
                });
            }
        }),
        ("transform depth cap", |r| {
            for _ in 0..=MAX_DEPTH {
                r.push_transform(Transform::new_translate(0.0, 0.0));
            }
        }),
        ("non-finite clip box", |r| {
            r.push_clip_box(RectF {
                x_min: f32::NAN,
                y_min: 0.0,
                x_max: 4.0,
                y_max: 4.0,
            });
            r.pop_clip();
        }),
        ("non-finite gradient", |r| {
            r.paint_gradient(&Gradient {
                geometry: Geometry::Radial {
                    c0: (0.0, f32::NAN),
                    r0: 0.0,
                    c1: (2.0, 2.0),
                    r1: 2.0,
                },
                line: black_to_white(GradientExtend::Pad),
            });
        }),
        ("non-finite stop", |r| {
            r.paint_gradient(&Gradient {
                geometry: Geometry::Sweep {
                    center: (2.0, 2.0),
                    start: 0.0,
                    end: 360.0,
                },
                line: ColorLine::new([stop(f32::INFINITY, 0, 0, 0, 255)], GradientExtend::Pad),
            });
        }),
    ];
    for (name, step) in cases {
        let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&glyphs);
        step(&mut r);
        assert!(r.degraded(), "{name}");
    }
    // A paint skipped inside an ignored subtree.
    let mut r = ColrRaster::new(4, 4, flip(4));
    for _ in 0..MAX_DEPTH {
        r.push_layer(CompositeMode::SourceOver);
    }
    assert!(!r.degraded(), "at the cap, not past it");
    // A layer dropped by the memory budget.
    let mut r = ColrRaster::new(MAX_SIDE, MAX_SIDE, flip(MAX_SIDE));
    for _ in 0..5 {
        r.push_layer(CompositeMode::SourceOver);
    }
    assert!(r.layers.len() < 5 && r.degraded(), "budget");
    // An outline with a NaN point.
    let mut r = ColrRaster::new(4, 4, flip(4)).with_outlines(&nan_glyph);
    r.outline_glyph(GlyphId(1));
    assert!(r.degraded(), "NaN outline");
    // A canvas that cannot be drawn at all.
    for (w, h, to_px) in [
        (0, 4, flip(4)),
        (MAX_SIDE + 1, 4, flip(4)),
        (
            4,
            4,
            Affine {
                a: f32::NAN,
                ..flip(4)
            },
        ),
    ] {
        assert!(ColrRaster::new(w, h, to_px).degraded(), "{w}x{h}");
    }
}

#[test]
fn far_geometry_is_clipped_not_bent() {
    // The edge (-100000, 0) to (500, 1000) crosses y = 990 near x = -502, so on that row
    // the shape to its left covers nothing at x >= 0. Clamping each axis to ±4096 px (as
    // before) moved the far end to (-4096, 0) and bent the edge right across x 0..454.
    let shape = Shapes(vec![
        Vec::new(),
        vec![vec![
            (-100_000.0, 0.0),
            (500.0, 1000.0),
            (-100_000.0, 1000.0),
        ]],
    ]);
    let mut r = ColrRaster::new(512, 1000, Affine::IDENTITY).with_outlines(&shape);
    r.outline_glyph(GlyphId(1));
    r.paint(solid(255, 255, 255, 255));
    assert!(!r.degraded());
    let out = r.finish();
    for x in 0..=454 {
        assert_eq!(px(&out, 512, x, 990), [0; 4], "x {x}");
    }
    // Where the edge is on the canvas (row 999: x from 399.5 to 500) it is drawn in place.
    assert_eq!(px(&out, 512, 300, 999), [255; 4]);
    assert_eq!(px(&out, 512, 505, 999), [0; 4]);
}

/// A version 1 `COLR` table whose base glyph list maps each `(glyph, paint bytes)`; paint
/// offsets inside the bytes are relative to their own paint, as in the font format.
fn colr_v1(bases: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut t = Vec::new();
    t.extend(1u16.to_be_bytes());
    t.extend(0u16.to_be_bytes());
    t.extend(0u32.to_be_bytes());
    t.extend(0u32.to_be_bytes());
    t.extend(0u16.to_be_bytes());
    // baseGlyphListOffset; no layer list, clip list or variations.
    t.extend(34u32.to_be_bytes());
    t.extend([0u8; 16]);
    let list_len = 4 + 6 * bases.len();
    t.extend((bases.len() as u32).to_be_bytes());
    let mut offset = list_len;
    for (glyph, paint) in bases {
        t.extend(glyph.to_be_bytes());
        t.extend((offset as u32).to_be_bytes());
        offset += paint.len();
    }
    for (_, paint) in bases {
        t.extend(paint);
    }
    t
}

fn f2dot14(v: f32) -> [u8; 2] {
    ((v * 16384.0) as i16).to_be_bytes()
}

/// A ColorLine: extend, then (offset, palette index, alpha) stops.
fn color_line(extend: u8, stops: &[(f32, u16, f32)]) -> Vec<u8> {
    let mut t = vec![extend];
    t.extend((stops.len() as u16).to_be_bytes());
    for &(o, p, a) in stops {
        t.extend(f2dot14(o));
        t.extend(p.to_be_bytes());
        t.extend(f2dot14(a));
    }
    t
}

#[test]
fn paints_a_colrv1_graph_from_a_font() {
    use crate::test_support::{cpal_table, latin_bytes, latin_glyph, with_table};
    // Glyph 1: a sweep gradient around (16, 16) from 0° (red) to 360° (blue), stored
    // with the angle bias (-1.0 and 1.0). Glyph 2: the outline of "I" in palette red at
    // half alpha.
    let mut sweep = vec![8, 0, 0, 12];
    sweep.extend(16i16.to_be_bytes());
    sweep.extend(16i16.to_be_bytes());
    sweep.extend(f2dot14(-1.0));
    sweep.extend(f2dot14(1.0));
    sweep.extend(color_line(0, &[(0.0, 0, 1.0), (1.0, 1, 1.0)]));
    let i = latin_glyph('I');
    let mut glyph = vec![10, 0, 0, 6];
    glyph.extend(i.to_be_bytes());
    glyph.extend([2]);
    glyph.extend(0u16.to_be_bytes());
    glyph.extend(f2dot14(0.5));
    let colr = colr_v1(&[(1, sweep), (2, glyph)]);
    let cpal = cpal_table(&[[255, 0, 0, 255], [0, 0, 255, 255]]);
    let bytes = with_table(&with_table(&latin_bytes(), b"COLR", &colr), b"CPAL", &cpal);
    let face = ttf_parser::Face::parse(&bytes, 0).expect("face");

    let mut r = ColrRaster::new(32, 32, flip(32)).with_outlines(&face);
    face.paint_color_glyph(GlyphId(1), 0, RgbaColor::new(0, 0, 0, 255), &mut r)
        .expect("painted");
    let out = r.finish();
    // Just above +x (screen: right, a little up) is the start: red. Just below it is the
    // end: blue. Straight left (180°) is halfway: premultiplied purple.
    assert!(
        near(px(&out, 32, 30, 15), [255, 0, 0, 255], 12),
        "{:?}",
        px(&out, 32, 30, 15)
    );
    assert!(
        near(px(&out, 32, 30, 16), [0, 0, 255, 255], 12),
        "{:?}",
        px(&out, 32, 30, 16)
    );
    assert!(
        near(px(&out, 32, 1, 15), [128, 0, 128, 255], 4),
        "{:?}",
        px(&out, 32, 1, 15)
    );

    // The glyph clip comes from the face's real outline, scaled to 32 px per 1000 units.
    let scale = 32.0 / f32::from(face.units_per_em());
    let to_px = Affine {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: -scale,
        e: 0.0,
        f: 28.0,
    };
    let mut r = ColrRaster::new(32, 32, to_px).with_outlines(&face);
    face.paint_color_glyph(GlyphId(2), 0, RgbaColor::new(0, 0, 0, 255), &mut r)
        .expect("painted");
    let out = r.finish();
    let painted: Vec<&[u8]> = out.chunks(4).filter(|p| p[3] > 0).collect();
    assert!(painted.len() > 20, "the I is drawn: {}", painted.len());
    assert!(painted.len() < 32 * 32 / 2, "and only the I");
    assert!(
        painted.iter().any(|p| p == &[127, 0, 0, 127]),
        "half-alpha red, premultiplied"
    );
}
