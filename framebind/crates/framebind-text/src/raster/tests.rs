use read_fonts::model::glyph::outline::PathSink;

use super::outline::{
    self, Drawn, MAX_OUTLINE_MEMORY_BYTES, MAX_OUTLINE_POINTS, OutlineScratch, OutlineSettings,
};
use super::*;
use crate::font::panic_on_call;
use crate::test_support::{colr_font_with, composite_bomb, latin_bytes, latin_glyph};

/// How far above the baseline, in font units, [`far_control_glyph`]'s control point lies.
const FAR: i16 = 30_000;

/// A simple `glyf` glyph of one contour: on-curve points at (0, 0) and (600, 0) and an
/// off-curve point at (300, [`FAR`]) between them. Its curve rises to half of [`FAR`], its
/// control box to all of it.
fn far_control_glyph() -> Vec<u8> {
    let mut g = Vec::new();
    for v in [1, 0, 0, 600, FAR] {
        g.extend(v.to_be_bytes());
    }
    // The last point of the contour, then no instructions.
    g.extend(2u16.to_be_bytes());
    g.extend(0u16.to_be_bytes());
    // On, off, on; no short or repeated coordinates, so each delta is an `i16`.
    g.extend([1u8, 0, 1]);
    for dx in [0i16, 300, 300] {
        g.extend(dx.to_be_bytes());
    }
    for dy in [0, FAR, -FAR] {
        g.extend(dy.to_be_bytes());
    }
    g
}

fn be16(t: &[u8], at: usize) -> usize {
    usize::from(u16::from_be_bytes([t[at], t[at + 1]]))
}

fn be32(t: &[u8], at: usize) -> usize {
    u32::from_be_bytes([t[at], t[at + 1], t[at + 2], t[at + 3]]) as usize
}

/// The tables of a single-face font, by tag, in directory order.
fn tables(font: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    (0..be16(font, 4))
        .map(|t| {
            let rec = 12 + 16 * t;
            let mut tag = [0; 4];
            tag.copy_from_slice(&font[rec..rec + 4]);
            let (at, len) = (be32(font, rec + 8), be32(font, rec + 12));
            (tag, font[at..at + len].to_vec())
        })
        .collect()
}

/// A single-face font of `tables`, which are sorted by tag. Checksums stay 0: no reader
/// here checks them.
fn font_of(mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|t| t.0);
    let mut out = 0x0001_0000u32.to_be_bytes().to_vec();
    out.extend((tables.len() as u16).to_be_bytes());
    out.extend([0u8; 6]);
    let head = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, bytes) in &tables {
        out.extend(tag);
        out.extend(0u32.to_be_bytes());
        out.extend(((head + body.len()) as u32).to_be_bytes());
        out.extend((bytes.len() as u32).to_be_bytes());
        body.extend(bytes);
        while !body.len().is_multiple_of(4) {
            body.push(0);
        }
    }
    out.extend(body);
    out
}

/// `font` (a single face with `glyf` outlines) with each glyph of `outlines` replaced by its
/// data: `glyf` and `loca` rebuilt with long offsets, which `head` then names.
fn with_glyphs(font: &[u8], outlines: &[(u16, &[u8])]) -> Vec<u8> {
    let mut tables = tables(font);
    let find = |tables: &[([u8; 4], Vec<u8>)], tag: &[u8; 4]| {
        tables.iter().position(|t| &t.0 == tag).expect("the table")
    };
    let head = find(&tables, b"head");
    let long = be16(&tables[head].1, 50) == 1;
    let glyphs = be16(&tables[find(&tables, b"maxp")].1, 4);
    let (loca, glyf) = (find(&tables, b"loca"), find(&tables, b"glyf"));
    let offset = |g: usize| {
        if long {
            be32(&tables[loca].1, 4 * g)
        } else {
            2 * be16(&tables[loca].1, 2 * g)
        }
    };
    let mut new_glyf = Vec::new();
    let mut new_loca = Vec::new();
    for g in 0..glyphs {
        new_loca.extend((new_glyf.len() as u32).to_be_bytes());
        if let Some((_, data)) = outlines.iter().find(|o| usize::from(o.0) == g) {
            new_glyf.extend(*data);
        } else {
            new_glyf.extend(&tables[glyf].1[offset(g)..offset(g + 1)]);
        }
        while !new_glyf.len().is_multiple_of(4) {
            new_glyf.push(0);
        }
    }
    new_loca.extend((new_glyf.len() as u32).to_be_bytes());
    tables[head].1[50..52].copy_from_slice(&1u16.to_be_bytes());
    tables[loca].1 = new_loca;
    tables[glyf].1 = new_glyf;
    font_of(tables)
}

/// The Latin fixture with "O" drawn as [`far_control_glyph`].
fn far_control_font() -> Font {
    let far = far_control_glyph();
    let bytes = with_glyphs(&latin_bytes(), &[(latin_glyph('O'), &far)]);
    Font::from_bytes(bytes, 0).expect("the font loads")
}

/// A simple glyph of `contours` contours that all end at its one point, (0, 0): read-fonts
/// counts the contours of a composite without a bound, and each needs room in its working
/// memory.
fn empty_contours_glyph(contours: i16) -> Vec<u8> {
    let mut g = Vec::new();
    for v in [contours, 0, 0, 0, 0] {
        g.extend(v.to_be_bytes());
    }
    for _ in 0..contours {
        g.extend(0u16.to_be_bytes());
    }
    // No instructions, one on-curve flag, then x and y as `i16`s.
    g.extend(0u16.to_be_bytes());
    g.push(1);
    g.extend([0u8; 4]);
    g
}

/// A composite glyph of `count` copies of `glyph`, each at (0, 0).
fn composite_of(glyph: u16, count: usize) -> Vec<u8> {
    const ARGS_ARE_XY_VALUES: u16 = 0x0002;
    const MORE_COMPONENTS: u16 = 0x0020;
    let mut g = Vec::new();
    for v in [-1i16, 0, 0, 0, 0] {
        g.extend(v.to_be_bytes());
    }
    for k in 0..count {
        let more = if k + 1 < count { MORE_COMPONENTS } else { 0 };
        g.extend((ARGS_ARE_XY_VALUES | more).to_be_bytes());
        g.extend(glyph.to_be_bytes());
        g.extend([0u8, 0]);
    }
    g
}

fn settings(px: f32, max_side_px: u32) -> OutlineSettings {
    OutlineSettings {
        px,
        offset_px: 0.0,
        embolden_px: 0.0,
        max_side_px,
    }
}

/// `glyph` of `font` through the outline path alone, as the grey path draws it.
fn draw_outline(font: &Font, glyph: u16, settings: OutlineSettings) -> Option<Drawn> {
    let mut scratch = OutlineScratch::default();
    font.call(|model| outline::draw(model, glyph, settings, &mut scratch))
}

fn request(glyph: u16, px: f32, format: ColorFormat, max_grey_px: u32) -> RasterRequest {
    RasterRequest {
        glyph,
        px,
        bucket: 0,
        weight: weight::REGULAR,
        format,
        max_grey_px,
    }
}

fn rasterise_alone(font: &Font, request: &RasterRequest) -> Option<Raster> {
    let look = weight::Raster::default();
    let mut scratch = RasterScratch::default();
    rasterise(font, &mut scratch, request, &look)
}

#[test]
fn far_control_points_are_refused_before_any_bitmap() {
    let font = far_control_font();
    let o = latin_glyph('O');
    // At 17 px the control box is 510 px tall and the curve half that: a 256 px atlas holds
    // the curve and not the box. zeno is never given it.
    let fills = outline::zeno_fills();
    assert!(matches!(
        draw_outline(&font, o, settings(17.0, 256)),
        Some(Drawn::TooBig)
    ));
    assert_eq!(outline::zeno_fills(), fills);
    assert!(matches!(
        draw_outline(&font, o, settings(17.0, 1024)),
        Some(Drawn::Coverage(_))
    ));
    // Through the painter: judged before the glyph is rasterised, and remembered.
    let mut p = crate::TextPainter::with_atlas(far_control_font(), 256, 256);
    let mut scene = framebind_render::scene::Scene::default();
    p.atlas_mut().begin_frame();
    p.draw(
        &mut scene,
        "O",
        (0.0, 300.0),
        17.0,
        framebind_render::color::Rgba(0, 0, 0, 255),
    );
    assert_eq!(p.rasterised(), 0);
    assert_eq!(p.atlas().len(), 0, "no glyph reached the atlas");
}

#[test]
fn outline_memory_past_its_bound_is_never_grown() {
    let (i, o) = (latin_glyph('I'), latin_glyph('O'));
    let contours = empty_contours_glyph(i16::MAX);
    // 128 copies of 32,767 contours: 2 bytes each, 8 MiB, twice the bound.
    let composite = composite_of(i, 128);
    let bytes = with_glyphs(&latin_bytes(), &[(i, &contours), (o, &composite)]);
    let font = Font::from_bytes(bytes, 0).expect("the font loads");
    let mut scratch = OutlineScratch::default();
    let drawn = font.call(|model| outline::draw(model, o, settings(17.0, 1024), &mut scratch));
    assert!(matches!(drawn, Some(Drawn::NoOutline)));
    assert_eq!(scratch.memory_len(), 0, "nothing grown for it");
    // One copy is within the bound, and the memory is grown for it.
    let drawn = font.call(|model| outline::draw(model, i, settings(17.0, 1024), &mut scratch));
    assert!(drawn.is_some());
    assert!(scratch.memory_len() > 0 && scratch.memory_len() <= MAX_OUTLINE_MEMORY_BYTES);
    // Through the painter: drawn blank, the font kept.
    let raster = rasterise_alone(&font, &request(o, 17.0, ColorFormat::Mono, 1024));
    assert!(matches!(raster, Some(Raster::Grey(b)) if b.w == 0));
    assert!(!font.is_retired());
}

#[test]
fn outline_memory_is_granted_up_to_its_bound() {
    let mut scratch = OutlineScratch::default();
    assert!(scratch.memory(MAX_OUTLINE_MEMORY_BYTES + 1).is_none());
    assert_eq!(scratch.memory_len(), 0);
    let at_the_bound = scratch.memory(MAX_OUTLINE_MEMORY_BYTES).map(|m| m.len());
    assert_eq!(at_the_bound, Some(MAX_OUTLINE_MEMORY_BYTES));
}

/// `n` points on a circle of radius 100 px around (100, 100), as one closed contour.
fn circle(scratch: &mut OutlineScratch, n: usize) {
    let mut pen = scratch.pen();
    for k in 0..n {
        let a = k as f32 / n as f32 * std::f32::consts::TAU;
        let (x, y) = (100.0 + 100.0 * a.cos(), 100.0 + 100.0 * a.sin());
        if k == 0 {
            pen.move_to(x, y);
        } else {
            pen.line_to(x, y);
        }
    }
    pen.close();
}

#[test]
fn outline_lists_past_their_bound_stay_bounded() {
    // The read-fonts bound on a `glyf` outline; a charstring has none of its own.
    assert_eq!(MAX_OUTLINE_POINTS, read_fonts::limits::MAX_OUTLINE_POINTS);
    let lists = |scratch: &OutlineScratch| scratch.held_bytes();
    let mut scratch = OutlineScratch::default();
    circle(&mut scratch, MAX_OUTLINE_POINTS);
    assert!(matches!(
        outline::fill(&mut scratch, settings(17.0, 1024)),
        Drawn::Coverage(_)
    ));
    let at_the_bound = lists(&scratch);
    // Four times as many points: nothing past the bound is kept, and the glyph is blank.
    let mut scratch = OutlineScratch::default();
    circle(&mut scratch, 4 * MAX_OUTLINE_POINTS);
    let fills = outline::zeno_fills();
    assert!(matches!(
        outline::fill(&mut scratch, settings(17.0, 1024)),
        Drawn::Blank
    ));
    assert_eq!(outline::zeno_fills(), fills);
    assert!(
        lists(&scratch) <= at_the_bound,
        "the lists grew past the bound"
    );
    // Verbs alone, with no point: bounded the same way.
    let mut scratch = OutlineScratch::default();
    let mut pen = scratch.pen();
    for _ in 0..4 * MAX_OUTLINE_POINTS {
        pen.close();
    }
    assert!(lists(&scratch) <= 2 * MAX_OUTLINE_POINTS);
}

#[test]
fn wipe_overwrites_and_frees_the_kept_outline() {
    let font = crate::test_support::latin_font();
    let mut scratch = OutlineScratch::default();
    let drawn = font
        .call(|model| outline::draw(model, latin_glyph('O'), settings(48.0, 1024), &mut scratch));
    assert!(matches!(drawn, Some(Drawn::Coverage(_))));
    let held = scratch.held_bytes();
    assert!(held > 0);
    assert_eq!(crate::atlas::wiped_by(|| scratch.wipe()), held);
    assert_eq!(scratch.held_bytes(), 0);
}

/// Each edge of a 10 px square moves out by the strength, whichever way the square winds:
/// FreeType's rule moves every point by the strength and then along the corner's bisector,
/// so the square grows by twice the strength towards the top and the right.
#[test]
fn emboldening_grows_squares_of_either_winding() {
    use zeno::{Point, Verb};
    let grown = |corners: [(f32, f32); 4]| {
        let mut points = corners.map(|(x, y)| Point::new(x, y)).to_vec();
        let verbs = [
            Verb::MoveTo,
            Verb::LineTo,
            Verb::LineTo,
            Verb::LineTo,
            Verb::Close,
        ];
        super::embolden::embolden(&mut points, &verbs, 1.0, 1.0);
        points.iter().map(|p| (p.x, p.y)).collect::<Vec<_>>()
    };
    let counter_clockwise = grown([(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
    assert_eq!(
        counter_clockwise,
        [(0.0, 0.0), (12.0, 0.0), (12.0, 12.0), (0.0, 12.0)]
    );
    let clockwise = grown([(0.0, 0.0), (0.0, 10.0), (10.0, 10.0), (10.0, 0.0)]);
    assert_eq!(
        clockwise,
        [(0.0, 0.0), (0.0, 12.0), (12.0, 12.0), (12.0, 0.0)]
    );
}

#[test]
fn a_paint_bomb_outline_too_big_is_refused() {
    // A COLRv1 "O" whose paint graph the budget refuses, so only its outline is left, at a
    // size whose outline no 64 px atlas holds: refused by the outline path itself.
    let o = latin_glyph('O');
    let bytes = colr_font_with(&[(o, 0)], &composite_bomb(14), &[], &[], &[]);
    let font = Font::from_bytes(bytes, 0).expect("font");
    let raster = rasterise_alone(&font, &request(o, 200.0, ColorFormat::ColrV1, 64));
    assert!(matches!(raster, Some(Raster::OutlineTooBig)));
    let raster = rasterise_alone(&font, &request(o, 20.0, ColorFormat::ColrV1, 64));
    assert!(
        matches!(raster, Some(Raster::Grey(b)) if b.w > 0),
        "small, it draws"
    );
}

#[test]
fn a_non_finite_outline_is_blank() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut scratch = OutlineScratch::default();
        let mut pen = scratch.pen();
        pen.move_to(0.0, 0.0);
        pen.line_to(bad, 5.0);
        pen.line_to(5.0, 0.0);
        pen.close();
        let fills = outline::zeno_fills();
        assert!(
            matches!(
                outline::fill(&mut scratch, settings(17.0, 1024)),
                Drawn::Blank
            ),
            "{bad}"
        );
        assert_eq!(outline::zeno_fills(), fills, "zeno is never given it");
    }
    // The same contour with finite points draws.
    let mut scratch = OutlineScratch::default();
    let mut pen = scratch.pen();
    pen.move_to(0.0, 0.0);
    pen.line_to(2.5, 5.0);
    pen.line_to(5.0, 0.0);
    pen.close();
    assert!(matches!(
        outline::fill(&mut scratch, settings(17.0, 1024)),
        Drawn::Coverage(b) if b.w == 5 && b.h == 5
    ));
}

#[test]
fn a_bold_outline_turned_non_finite_is_blank() {
    // Points so far apart that an edge between them is longer than an `f32` holds: emboldening
    // turns them into NaN, which zeno is never given.
    let draw = |embolden_px| {
        let mut scratch = OutlineScratch::default();
        let mut pen = scratch.pen();
        pen.move_to(0.0, 0.0);
        pen.line_to(3.0e38, 0.0);
        pen.line_to(-3.0e38, 1.0);
        pen.close();
        let settings = OutlineSettings {
            embolden_px,
            ..settings(17.0, 1024)
        };
        outline::fill(&mut scratch, settings)
    };
    let fills = outline::zeno_fills();
    assert!(matches!(draw(1.0), Drawn::Blank));
    assert!(
        matches!(draw(0.0), Drawn::TooBig),
        "finite, and far too big"
    );
    assert_eq!(outline::zeno_fills(), fills, "zeno is never given either");
}

#[test]
fn a_glyph_without_an_outline_is_blank() {
    let font = crate::test_support::latin_font();
    let past = u16::MAX;
    assert!(matches!(
        draw_outline(&font, past, settings(17.0, 1024)),
        Some(Drawn::NoOutline)
    ));
    let raster = rasterise_alone(&font, &request(past, 17.0, ColorFormat::Mono, 1024));
    assert!(matches!(raster, Some(Raster::Grey(b)) if b.w == 0 && b.data.is_empty()));
    // The space has an outline with no contour: blank too.
    let space = latin_glyph(' ');
    assert!(matches!(
        draw_outline(&font, space, settings(17.0, 1024)),
        Some(Drawn::Blank)
    ));
}

#[test]
fn a_panic_while_drawing_retires_the_font() {
    let font = crate::test_support::latin_font();
    let o = latin_glyph('O');
    let drawn = rasterise_alone(&font, &request(o, 17.0, ColorFormat::Mono, 1024));
    assert!(matches!(drawn, Some(Raster::Grey(b)) if b.w > 0));
    // The outline's draw is the next model call: it panics, inside the boundary.
    panic_on_call(0);
    assert!(rasterise_alone(&font, &request(o, 17.0, ColorFormat::Mono, 1024)).is_none());
    assert!(font.is_retired());
    assert!(rasterise_alone(&font, &request(o, 17.0, ColorFormat::Mono, 1024)).is_none());
}

#[test]
fn a_font_retired_while_drawing_is_reported_once() {
    let mut p = crate::TextPainter::new(crate::test_support::latin_font());
    let mut scene = framebind_render::scene::Scene::default();
    let ink = framebind_render::color::Rgba(0, 0, 0, 255);
    p.draw(&mut scene, "H", (0.0, 40.0), 17.0, ink);
    let layout = p.layout("O", &crate::TextStyle::new(17.0), None);
    assert!(!p.fonts_pending());
    // The miss's first model call, its weight and size check, panics.
    panic_on_call(0);
    p.draw_layout(&mut scene, &layout, (0.0, 80.0), ink);
    assert!(p.fonts().primary().is_retired());
    assert!(p.fonts_pending());
    assert!(p.poll_fonts(), "the host lays its text out again");
    // A layout made before the retirement, drawn again, misses again: the retired primary
    // stays in its slot, and is not reported a second time.
    p.draw_layout(&mut scene, &layout, (0.0, 80.0), ink);
    assert!(!p.fonts_pending());
    assert!(!p.poll_fonts(), "once");
}

#[test]
fn the_grey_path_never_calls_swash() {
    let font = crate::test_support::latin_font();
    let before = swash_renders();
    for c in ['H', 'a', 'g'] {
        let raster = rasterise_alone(
            &font,
            &request(latin_glyph(c), 17.0, ColorFormat::Mono, 1024),
        );
        assert!(matches!(raster, Some(Raster::Grey(b)) if b.w > 0), "{c}");
    }
    assert_eq!(swash_renders(), before);
}
