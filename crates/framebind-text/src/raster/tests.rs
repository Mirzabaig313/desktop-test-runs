use read_fonts::model::glyph::outline::PathSink;

use super::outline::{
    self, Drawn, MAX_OUTLINE_MEMORY_BYTES, MAX_OUTLINE_POINTS, OutlineScratch, OutlineSettings,
};
use super::png::tests::fonts::{
    be16, be32, cff_font, font_of, name_table, square_charstring, tables,
};
use super::work::Work;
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

/// `font` (a single face with `glyf` outlines) with each glyph of `outlines` replaced by its
/// data: `glyf` and `loca` rebuilt with long offsets, which `head` then names.
pub(crate) fn with_glyphs(font: &[u8], outlines: &[(u16, &[u8])]) -> Vec<u8> {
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
pub(super) fn composite_of(glyph: u16, count: usize) -> Vec<u8> {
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

/// Fills the outline drawn last into `scratch`, within the budget of a glyph of its own.
fn fill(scratch: &mut OutlineScratch, settings: OutlineSettings) -> Drawn {
    outline::fill(scratch, settings, &Work::of_glyph(settings.px))
}

/// `glyph` of `font` through the outline path alone, as the grey path draws it.
fn draw_outline(font: &Font, glyph: u16, settings: OutlineSettings) -> Option<Drawn> {
    let mut scratch = OutlineScratch::default();
    font.call(|model| outline::draw(model, glyph, settings, &mut scratch))
}

pub(super) fn request(glyph: u16, px: f32, format: ColorFormat, max_grey_px: u32) -> RasterRequest {
    RasterRequest {
        glyph,
        px,
        bucket: 0,
        weight: weight::REGULAR,
        format,
        max_grey_px,
    }
}

pub(super) fn rasterise_alone(font: &Font, request: &RasterRequest) -> Option<Raster> {
    let look = weight::Raster::default();
    let mut scratch = RasterScratch::default();
    rasterise(font, &mut scratch, request, &look)
}

#[test]
fn far_control_points_are_refused_before_any_bitmap() {
    let font = far_control_font();
    let o = latin_glyph('O');
    // At 17 px the control box is 510 px tall and the curve half that: a 256 px atlas holds
    // the curve and not the box. It is never filled.
    let fills = fill::fills();
    assert!(matches!(
        draw_outline(&font, o, settings(17.0, 256)),
        Some(Drawn::TooBig)
    ));
    assert_eq!(fill::fills(), fills);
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
    let contours = empty_contours_glyph(20_000);
    // 240 copies of 20,000 contours: 2 bytes each, 9.6 MB, twice the bound.
    let composite = composite_of(i, 240);
    let bytes = with_glyphs(&latin_bytes(), &[(i, &contours), (o, &composite)]);
    let font = Font::from_bytes(bytes, 0).expect("the font loads");
    let mut scratch = OutlineScratch::default();
    let drawn = font.call(|model| outline::draw(model, o, settings(17.0, 1024), &mut scratch));
    assert!(matches!(drawn, Some(Drawn::Refused)));
    assert_eq!(scratch.memory_len(), 0, "nothing grown for it");
    // One copy is within the bound, and the memory is grown for it.
    let drawn = font.call(|model| outline::draw(model, i, settings(17.0, 1024), &mut scratch));
    assert!(drawn.is_some());
    assert!(scratch.memory_len() > 0 && scratch.memory_len() <= MAX_OUTLINE_MEMORY_BYTES);
    // Through the painter: drawn blank, the font kept.
    let raster = rasterise_alone(&font, &request(o, 17.0, ColorFormat::Mono, 1024));
    assert!(matches!(raster, Some(Raster::Refused)));
    assert!(!font.is_retired());
}

#[test]
fn colr_outlines_past_the_memory_bound_are_refused() {
    use crate::colr::{self, ColrGlyph};
    use crate::test_support::{SOLID, glyph_over, with_table};
    let (i, o) = (latin_glyph('I'), latin_glyph('O'));
    let contours = empty_contours_glyph(i16::MAX);
    // "O" is 128 copies of 32,767 contours (8 MiB of working memory), and its COLRv1 glyph
    // clips to that outline.
    let composite = composite_of(i, 128);
    let mut bytes = with_glyphs(&latin_bytes(), &[(i, &contours), (o, &composite)]);
    let color = colr_font_with(&[(o, 0)], &glyph_over(&SOLID), &[], &[], &[]);
    for (tag, data) in tables(&color) {
        if &tag == b"COLR" || &tag == b"CPAL" {
            bytes = with_table(&bytes, &tag, &data);
        }
    }
    let font = Font::from_bytes(bytes, 0).expect("the font loads");
    assert_eq!(font.color_format(), ColorFormat::ColrV1);
    let mut scratch = OutlineScratch::default();
    let drawn = font.call(|model| colr::draw(model, o, 32.0, &mut scratch, colr::Records::Graph));
    assert!(matches!(drawn, Some(ColrGlyph::Failed)), "{drawn:?}");
    assert_eq!(scratch.memory_len(), 0, "nothing grown for it");
    // Through the painter: no color and no outline, the font kept.
    let raster = rasterise_alone(&font, &request(o, 32.0, ColorFormat::ColrV1, 1024));
    assert!(matches!(raster, Some(Raster::Missing)));
    assert!(!font.is_retired());
}

/// A simple `glyf` glyph of one contour of `n` on-curve points on a circle of radius 400
/// units around (500, 400).
fn ring_glyph(n: usize) -> Vec<u8> {
    let points: Vec<(i16, i16)> = (0..n)
        .map(|k| {
            let a = k as f32 / n as f32 * std::f32::consts::TAU;
            (
                (500.0 + 400.0 * a.cos()) as i16,
                (400.0 + 400.0 * a.sin()) as i16,
            )
        })
        .collect();
    let mut g = Vec::new();
    for v in [1i16, 100, 0, 900, 800] {
        g.extend(v.to_be_bytes());
    }
    g.extend(((n - 1) as u16).to_be_bytes());
    g.extend(0u16.to_be_bytes());
    // On-curve, x and y as `i16` deltas.
    g.extend(std::iter::repeat_n(1u8, n));
    let mut last = (0i16, 0i16);
    let mut ys = Vec::new();
    for &(x, y) in &points {
        g.extend((x - last.0).to_be_bytes());
        ys.extend((y - last.1).to_be_bytes());
        last = (x, y);
    }
    g.extend(ys);
    g
}

#[test]
fn colr_glyphs_past_their_work_draw_the_outline() {
    use crate::colr::{self, ColrGlyph};
    use crate::test_support::{SOLID, with_table};
    let (i, o) = (latin_glyph('I'), latin_glyph('O'));
    // "I" is a ring of 8,000 points; "O" paints it in `layers` layers. With no clip list, the
    // bounds pass and the painting each draw every layer: 2 × 8,000 points a layer.
    let ring = ring_glyph(8_000);
    let base = with_glyphs(&latin_bytes(), &[(i, &ring)]);
    let font_of_layers = |layers: u8| {
        let mut paints = vec![1, layers, 0, 0, 0, 0, 10, 0, 0, 6];
        paints.extend(i.to_be_bytes());
        paints.extend(SOLID);
        let color = colr_font_with(&[(o, 0)], &paints, &vec![6; usize::from(layers)], &[], &[]);
        let mut bytes = base.clone();
        for (tag, data) in tables(&color) {
            if &tag == b"COLR" || &tag == b"CPAL" {
                bytes = with_table(&bytes, &tag, &data);
            }
        }
        Font::from_bytes(bytes, 0).expect("the font loads")
    };
    let draw = |font: &Font| {
        let mut scratch = OutlineScratch::default();
        font.call(|model| colr::draw(model, o, 32.0, &mut scratch, colr::Records::Graph))
    };
    let within = font_of_layers(7);
    assert!(matches!(draw(&within), Some(ColrGlyph::Drawn { .. })));
    // 255 layers draw 4,080,000 points, more work than a colour glyph's outlines may cost.
    let past = font_of_layers(255);
    assert!(matches!(draw(&past), Some(ColrGlyph::Failed)));
    let raster = rasterise_alone(&past, &request(o, 32.0, ColorFormat::ColrV1, 1024));
    assert!(matches!(raster, Some(Raster::Grey(b)) if b.w > 0));
    assert!(!past.is_retired());
}

/// An outline that leaves the canvas is flattened and clipped to it: each point is paid for when it
/// is made, 20 units, besides what reading it and filling it cost.
#[test]
fn flattening_an_outline_is_paid_for() {
    use crate::colr::{self, ColrGlyph};
    use crate::test_support::SOLID;
    let (i, o) = (latin_glyph('I'), latin_glyph('O'));
    let ring = ring_glyph(8_000);
    let base = with_glyphs(&latin_bytes(), &[(i, &ring)]);
    // "O" paints the ring in `layers` layers, in a clip box that holds its left part.
    let is_drawn = |layers: u8| {
        let mut paints = vec![1, layers, 0, 0, 0, 0, 10, 0, 0, 6];
        paints.extend(i.to_be_bytes());
        paints.extend(SOLID);
        let color = colr_font_with(&[(o, 0)], &paints, &vec![6; usize::from(layers)], &[], &[]);
        let mut all = tables(&base);
        for (tag, mut table) in tables(&color) {
            if &tag == b"COLR" {
                // The clip list: format 1, one record for "O", its box at 12 from the list.
                let at = table.len() as u32;
                table[22..26].copy_from_slice(&at.to_be_bytes());
                table.extend([1, 0, 0, 0, 1]);
                table.extend([o.to_be_bytes(), o.to_be_bytes()].concat());
                table.extend([0, 0, 12, 1]);
                table.extend([0i16, 0, 500, 800].iter().flat_map(|v| v.to_be_bytes()));
            }
            if &tag == b"COLR" || &tag == b"CPAL" {
                all.push((tag, table));
            }
        }
        let font = Font::from_bytes(font_of(all), 0).expect("the font loads");
        let mut scratch = OutlineScratch::default();
        match font.call(|model| colr::draw(model, o, 32.0, &mut scratch, colr::Records::Graph)) {
            Some(ColrGlyph::Drawn { w, .. }) => {
                assert!(w <= 18, "the clip box is 16 px wide: {w}");
                true
            }
            other => {
                assert!(matches!(other, Some(ColrGlyph::Failed)));
                false
            }
        }
    };
    // About 360,000 units a layer, 160,000 of them for its points, of a budget of 2,964,000.
    assert!(is_drawn(8));
    assert!(!is_drawn(10));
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
    // More points than the budget of a glyph pays for: the lists have a bound of their own.
    assert!(matches!(
        outline::fill(&mut scratch, settings(17.0, 1024), &Work::new(u64::MAX)),
        Drawn::Coverage(_)
    ));
    let at_the_bound = lists(&scratch);
    // Four times as many points: nothing past the bound is kept, and the glyph is blank.
    let mut scratch = OutlineScratch::default();
    circle(&mut scratch, 4 * MAX_OUTLINE_POINTS);
    let fills = fill::fills();
    assert!(matches!(
        fill(&mut scratch, settings(17.0, 1024)),
        Drawn::Blank
    ));
    assert_eq!(fill::fills(), fills);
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

/// A list that outgrows its block moves to a new one and wipes the old, so growing leaves no
/// block of the outline for the allocator.
#[test]
fn the_pen_wipes_the_blocks_growth_leaves() {
    let mut scratch = OutlineScratch::default();
    let (lists, bytes) = crate::wrap::list_wipes();
    circle(&mut scratch, 200);
    let (grown, wiped) = crate::wrap::list_wipes();
    // 200 points and 201 verbs: each list outgrows its first block of 64 items twice.
    assert_eq!(grown - lists, 4);
    let point = std::mem::size_of::<zeno::Point>();
    let verb = std::mem::size_of::<zeno::Verb>();
    assert_eq!(wiped - bytes, (64 + 128) * (point + verb));
}

/// The working memory read-fonts is lent is wiped before it grows, so the old block that is
/// freed holds no glyph's working data, and what it hands out next reads zero.
#[test]
fn the_working_memory_is_wiped_before_it_grows() {
    let mut scratch = OutlineScratch::default();
    scratch.memory(1000).expect("fits").fill(0xAB);
    let (lists, bytes) = crate::wrap::list_wipes();
    let grown = scratch.memory(5000).expect("fits");
    assert!(grown.iter().all(|&b| b == 0), "the old bytes are gone");
    let (after, wiped) = crate::wrap::list_wipes();
    assert_eq!(after - lists, 1);
    assert!(wiped - bytes >= 1000);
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
        let fills = fill::fills();
        assert!(
            matches!(fill(&mut scratch, settings(17.0, 1024)), Drawn::Blank),
            "{bad}"
        );
        assert_eq!(fill::fills(), fills, "it is never filled");
    }
    // The same contour with finite points draws.
    let mut scratch = OutlineScratch::default();
    let mut pen = scratch.pen();
    pen.move_to(0.0, 0.0);
    pen.line_to(2.5, 5.0);
    pen.line_to(5.0, 0.0);
    pen.close();
    assert!(matches!(
        fill(&mut scratch, settings(17.0, 1024)),
        Drawn::Coverage(b) if b.w == 5 && b.h == 5
    ));
}

#[test]
fn a_bold_outline_turned_non_finite_is_blank() {
    // Points so far apart that an edge between them is longer than an `f32` holds: emboldening
    // turns them into NaN, which are never filled.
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
        fill(&mut scratch, settings)
    };
    let fills = fill::fills();
    assert!(matches!(draw(1.0), Drawn::Blank));
    assert!(
        matches!(draw(0.0), Drawn::TooBig),
        "finite, and far too big"
    );
    assert_eq!(fill::fills(), fills, "neither is filled");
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
fn a_panic_while_painting_color_retires_the_font() {
    use crate::test_support::{NOTO_EMOJI, noto_colrv1_bytes};
    let font = Font::from_bytes(noto_colrv1_bytes(), 0).expect("font");
    let glyph = crate::shape(&font, NOTO_EMOJI[0], 32.0)[0].id;
    let color = request(glyph, 32.0, ColorFormat::ColrV1, 1024);
    assert!(matches!(
        rasterise_alone(&font, &color),
        Some(Raster::Color(_))
    ));
    // The paint's model call is the next one: it panics, inside the boundary.
    panic_on_call(0);
    assert!(rasterise_alone(&font, &color).is_none());
    assert!(font.is_retired());
    assert!(rasterise_alone(&font, &color).is_none());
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
fn the_grey_path_draws_outlines() {
    let font = crate::test_support::latin_font();
    for c in ['H', 'a', 'g'] {
        let raster = rasterise_alone(
            &font,
            &request(latin_glyph(c), 17.0, ColorFormat::Mono, 1024),
        );
        assert!(matches!(raster, Some(Raster::Grey(b)) if b.w > 0), "{c}");
    }
}

#[test]
fn the_layers_path_draws_either_table_version() {
    use crate::test_support::colr_font_bytes;
    for version in [0, 1] {
        let font = Font::from_bytes(colr_font_bytes(version), 0).expect("font");
        assert_eq!(font.color_format(), ColorFormat::Layers);
        let drawn = rasterise_alone(
            &font,
            &request(latin_glyph('O'), 32.0, ColorFormat::Layers, 1024),
        );
        assert!(
            matches!(drawn, Some(Raster::Color(b)) if b.w > 0),
            "version {version}"
        );
    }
}

#[test]
fn strike_fonts_fall_to_layers_then_outline() {
    use crate::test_support::{cbdt_font_bytes, colr_table, cpal_table, with_table};
    // The strike holds "O"; "I" has version 0 layers (one opaque red layer); "H" has neither.
    let (o, i, h) = (latin_glyph('O'), latin_glyph('I'), latin_glyph('H'));
    let colr = colr_table(0, &[(i, &[(i, 0)])]);
    let with_colr = with_table(&cbdt_font_bytes(false, 2, 5), b"COLR", &colr);
    let bytes = with_table(&with_colr, b"CPAL", &cpal_table(&[[255, 0, 0, 255]]));
    let font = Font::from_bytes(bytes, 0).expect("font");
    assert_eq!(font.color_format(), ColorFormat::Bitmap);
    let at = |glyph| rasterise_alone(&font, &request(glyph, 32.0, ColorFormat::Bitmap, 1024));
    assert!(matches!(at(o), Some(Raster::Color(b)) if b.w > 0));
    let Some(Raster::Color(layers)) = at(i) else {
        panic!("I is drawn from its layers");
    };
    let opaque: Vec<&[u8]> = layers.data.chunks(4).filter(|p| p[3] == 255).collect();
    assert!(!opaque.is_empty() && opaque.iter().all(|p| p[..3] == [255, 0, 0]));
    assert!(matches!(at(h), Some(Raster::Grey(b)) if b.w > 0));
}

#[test]
fn strike_fonts_paint_graphs_after_the_strike() {
    // The strike holds "O"; "H" has a version 1 paint graph (a red fill of "O"), "I" nothing.
    let (o, i, h) = (latin_glyph('O'), latin_glyph('I'), latin_glyph('H'));
    let bytes = crate::test_support::strike_font_with_graph_bytes();
    let font = Font::from_bytes(bytes, 0).expect("font");
    assert_eq!(font.color_format(), ColorFormat::Bitmap);
    let at = |glyph| rasterise_alone(&font, &request(glyph, 32.0, ColorFormat::Bitmap, 1024));
    assert!(matches!(at(o), Some(Raster::Color(b)) if b.w > 0));
    let Some(Raster::Color(graph)) = at(h) else {
        panic!("H is drawn from its paint graph");
    };
    let opaque: Vec<&[u8]> = graph.data.chunks(4).filter(|p| p[3] == 255).collect();
    assert!(!opaque.is_empty() && opaque.iter().all(|p| p[..3] == [255, 0, 0]));
    assert!(matches!(at(i), Some(Raster::Grey(b)) if b.w > 0));
}

#[test]
fn a_65535_layer_glyph_draws_its_outline() {
    use crate::test_support::{colr_table, cpal_table, with_table};
    // "O" with 65,535 layers of "O": refused by the paint budget, so the glyph is drawn
    // from its plain outline, and the font is kept.
    let o = latin_glyph('O');
    let layers = vec![(o, 0u16); 65_535];
    let colr = colr_table(0, &[(o, &layers)]);
    let with_colr = with_table(&latin_bytes(), b"COLR", &colr);
    let bytes = with_table(&with_colr, b"CPAL", &cpal_table(&[[255, 0, 0, 255]]));
    let font = Font::from_bytes(bytes, 0).expect("font");
    assert_eq!(font.color_format(), ColorFormat::Layers);
    let drawn = rasterise_alone(&font, &request(o, 32.0, ColorFormat::Layers, 1024));
    assert!(matches!(drawn, Some(Raster::Grey(b)) if b.w > 0));
    assert!(!font.is_retired());
}

#[test]
fn layers_past_the_memory_bound_draw_the_outline() {
    use crate::colr::{self, ColrGlyph};
    use crate::test_support::{colr_table, cpal_table, with_table};
    // "H" is one version 0 layer of "O", 128 copies of 32,767 contours (8 MiB of working
    // memory): the layer is refused, so "H" is not drawn blank but from its outline.
    let (h, i, o) = (latin_glyph('H'), latin_glyph('I'), latin_glyph('O'));
    let contours = empty_contours_glyph(i16::MAX);
    let composite = composite_of(i, 128);
    let glyphs = with_glyphs(&latin_bytes(), &[(i, &contours), (o, &composite)]);
    let colr = colr_table(0, &[(h, &[(o, 0)])]);
    let with_colr = with_table(&glyphs, b"COLR", &colr);
    let bytes = with_table(&with_colr, b"CPAL", &cpal_table(&[[255, 0, 0, 255]]));
    let font = Font::from_bytes(bytes, 0).expect("the font loads");
    assert_eq!(font.color_format(), ColorFormat::Layers);
    let mut scratch = OutlineScratch::default();
    let drawn = font.call(|model| colr::draw(model, h, 32.0, &mut scratch, colr::Records::Layers));
    assert!(matches!(drawn, Some(ColrGlyph::Failed)), "{drawn:?}");
    assert_eq!(scratch.memory_len(), 0, "nothing grown for it");
    let raster = rasterise_alone(&font, &request(h, 32.0, ColorFormat::Layers, 1024));
    assert!(matches!(raster, Some(Raster::Grey(b)) if b.w > 0));
    assert!(!font.is_retired());
}

#[test]
fn broken_layers_draw_the_outline() {
    use crate::colr::{self, ColrGlyph};
    use crate::test_support::{
        colr_font_with, colr_table, cpal_table, latin_num_glyphs, with_table,
    };
    let o = latin_glyph('O');
    let past = latin_num_glyphs() + 5;
    let with_colr = |colr: &[u8]| {
        let bytes = with_table(&latin_bytes(), b"COLR", colr);
        with_table(&bytes, b"CPAL", &cpal_table(&[[255, 0, 0, 255]]))
    };
    let fonts = [
        // A layer whose glyph is past the font's glyphs: it has no outline, so the glyph draws
        // its own outline.
        with_colr(&colr_table(0, &[(o, &[(o, 0), (past, 0)])])),
        // A palette index past palette 0.
        with_colr(&colr_table(0, &[(o, &[(o, 5)])])),
        // A record of three layers where the layer records hold one.
        colr_font_with(&[], &[], &[], &[(o, 0, 3)], &[(o, 0)]),
    ];
    for (n, bytes) in fonts.into_iter().enumerate() {
        let font = Font::from_bytes(bytes, 0).expect("the font loads");
        assert_eq!(font.color_format(), ColorFormat::Layers, "font {n}");
        let mut scratch = OutlineScratch::default();
        let drawn =
            font.call(|model| colr::draw(model, o, 32.0, &mut scratch, colr::Records::Layers));
        assert!(
            matches!(drawn, Some(ColrGlyph::Failed)),
            "font {n}: {drawn:?}"
        );
        let raster = rasterise_alone(&font, &request(o, 32.0, ColorFormat::Layers, 1024));
        assert!(
            matches!(raster, Some(Raster::Grey(b)) if b.w > 0),
            "font {n}"
        );
    }
}

#[test]
fn charstring_layers_past_their_work_draw_the_outline() {
    use crate::colr::{self, ColrGlyph};
    use crate::test_support::{colr_table, cpal_table, with_table};
    // "H" is `layers` layers of "O", a square drawn by a `CFF` charstring of 30,000 bytes that
    // push a number and drop it. Each layer is read twice, by the bounds pass and by the
    // painting.
    let (h, o) = (latin_glyph('H'), latin_glyph('O'));
    let long = [[139, 12, 18].repeat(10_000), square_charstring()].concat();
    let base = cff_font(&[(o, long), (h, square_charstring())]);
    let font_of_layers = |layers: usize| {
        let colr = colr_table(0, &[(h, &vec![(o, 0u16); layers])]);
        let bytes = with_table(
            &with_table(&base, b"COLR", &colr),
            b"CPAL",
            &cpal_table(&[[255, 0, 0, 255]]),
        );
        Font::from_bytes(bytes, 0).expect("the font loads")
    };
    let draw = |font: &Font| {
        let mut scratch = OutlineScratch::default();
        font.call(|model| colr::draw(model, h, 32.0, &mut scratch, colr::Records::Layers))
    };
    assert!(matches!(
        draw(&font_of_layers(3)),
        Some(ColrGlyph::Drawn { .. })
    ));
    let past = font_of_layers(200);
    assert!(matches!(draw(&past), Some(ColrGlyph::Failed)));
    let raster = rasterise_alone(&past, &request(h, 32.0, ColorFormat::Layers, 1024));
    assert!(matches!(raster, Some(Raster::Grey(b)) if b.w > 0));
    assert!(!past.is_retired());
}

/// The strikes of a font are looked through for each glyph: past their bound none is, and the
/// glyph is drawn from its outline.
#[test]
fn too_many_strikes_are_not_searched() {
    use super::png::decodes;
    use super::png::tests::fonts::SbixEntry;
    use super::strike::MAX_STRIKE_TABLES;
    let o = latin_glyph('O');
    let image = strike_png(4, 4, &solid(16, [9, 9, 9, 255]));
    let entries = [SbixEntry::png(o, &image)];
    let font = |strikes: usize| {
        let mut all: Vec<(u16, &[SbixEntry<'_>])> = vec![(1, &[]); strikes - 1];
        all.push((32, &entries));
        sbix_font(&all)
    };
    let before = decodes();
    let drawn = strike_at(&font(MAX_STRIKE_TABLES), o, 32.0);
    assert!(matches!(drawn, Some(Raster::Color(b)) if b.w == 4));
    let drawn = strike_at(&font(MAX_STRIKE_TABLES + 1), o, 32.0);
    assert!(matches!(drawn, Some(Raster::Grey(b)) if b.w > 0));
    assert_eq!(decodes(), before + 1);
}

/// A `w` x `h` RGBA PNG of `rgba`, filtered with Paeth and compressed with Huffman codes of its
/// own.
fn strike_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    use super::png::tests::encode::{Deflate, Spec, png};
    png(&Spec {
        w,
        h,
        color_type: 6,
        depth: 8,
        rows: rgba,
        filters: &[4],
        deflate: Deflate::Dynamic,
        idat_chunks: 1,
        palette: &[],
        trns: &[],
    })
}

/// `n` pixels of the straight colour `rgba`.
fn solid(n: u32, rgba: [u8; 4]) -> Vec<u8> {
    rgba.repeat(n as usize)
}

/// The Latin fixture with an `sbix` table of these strikes.
fn sbix_font(strikes: &[(u16, &[super::png::tests::fonts::SbixEntry<'_>])]) -> Font {
    use super::png::tests::fonts::sbix_strikes;
    use crate::test_support::{latin_num_glyphs, with_table};
    let sbix = sbix_strikes(latin_num_glyphs(), strikes);
    Font::from_bytes(with_table(&latin_bytes(), b"sbix", &sbix), 0).expect("the font loads")
}

/// The committed strike fixture: "I" and "O" are a red disc of 32 px at 32 ppem (`CBDT`).
fn strike_fixture() -> Font {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/MPLUS1p-Latin-CBDT.ttf"
    );
    Font::from_bytes(std::fs::read(path).expect("the fixture"), 0).expect("it loads")
}

fn strike_at(font: &Font, glyph: u16, px: f32) -> Option<Raster> {
    rasterise_alone(font, &request(glyph, px, ColorFormat::Bitmap, 1024))
}

#[test]
fn the_strike_path_draws_at_any_size() {
    let font = strike_fixture();
    for px in [32.0, 16.0, 40.0] {
        let drawn = strike_at(&font, latin_glyph('O'), px);
        assert!(
            matches!(drawn, Some(Raster::Color(b)) if b.w > 0),
            "{px} px"
        );
    }
}

/// The decoder's rows are wiped after the bitmap is made, and at a scale the decoded image and
/// the rows between the scaling's passes too; the scaled image is the bitmap.
#[test]
fn strike_buffers_are_wiped_after_drawing() {
    use crate::atlas::wiped_by;
    let font = strike_fixture();
    let o = latin_glyph('O');
    // RGBA rows lose their filter bytes in place: the 32 bytes left at the end are wiped, and
    // the rows are the bitmap.
    let tail = 32;
    let mut drawn = None;
    assert_eq!(wiped_by(|| drawn = strike_at(&font, o, 32.0)), tail);
    assert!(matches!(&drawn, Some(Raster::Color(b)) if b.w == 32));
    // The scaling's floats, for windows of 8 pixels: a source row of 32 pixels and room for a
    // window, 8 each, and 10 rows of 16 pixels, 4 each (the 8 kept, and each pass's sums).
    let (decoded, between) = (32 * 32 * 4, (40 * 8 + 10 * 16 * 4) * 4);
    assert_eq!(
        wiped_by(|| drawn = strike_at(&font, o, 16.0)),
        tail + decoded + between
    );
    assert!(matches!(drawn, Some(Raster::Color(b)) if b.w == 16));
}

/// A bitmap whose header says it is over [`super::png::MAX_STRIKE_SIDE_PX`] wide is not
/// decoded: the glyph is drawn from its outline. One at the bound is drawn.
#[test]
fn strike_sides_past_the_bound_are_not_decoded() {
    use super::png::tests::fonts::SbixEntry;
    use super::png::{MAX_STRIKE_SIDE_PX, decodes};
    let o = latin_glyph('O');
    let side = MAX_STRIKE_SIDE_PX;
    let at_bound = strike_png(side, 1, &solid(side, [9, 9, 9, 255]));
    let past = strike_png(side + 1, 1, &solid(side + 1, [9, 9, 9, 255]));
    let font = sbix_font(&[(32, &[SbixEntry::png(o, &at_bound)])]);
    let before = decodes();
    assert!(matches!(strike_at(&font, o, 32.0), Some(Raster::Color(b)) if b.w == side));
    assert_eq!(decodes(), before + 1);
    let font = sbix_font(&[(32, &[SbixEntry::png(o, &past)])]);
    let drawn = strike_at(&font, o, 32.0);
    assert!(
        matches!(drawn, Some(Raster::Grey(b)) if b.w > 0),
        "the outline"
    );
    assert_eq!(decodes(), before + 1, "not decoded");
}

/// A glyph whose PNG the decoder refuses is drawn from its outline, and with no outline is
/// missing; the atlas keeps it, so the PNG is decoded once.
#[test]
fn a_bad_png_falls_to_the_outline_once() {
    use super::png::decodes;
    use super::png::tests::fonts::SbixEntry;
    let (o, space) = (latin_glyph('O'), latin_glyph(' '));
    let mut bad = strike_png(4, 4, &solid(16, [200, 0, 0, 255]));
    let crc = bad.len() - 13;
    bad[crc] ^= 1;
    let entries = [SbixEntry::png(space, &bad), SbixEntry::png(o, &bad)];
    let font = sbix_font(&[(32, &entries)]);
    assert!(matches!(strike_at(&font, o, 32.0), Some(Raster::Grey(b)) if b.w > 0));
    assert!(matches!(
        strike_at(&font, space, 32.0),
        Some(Raster::Missing)
    ));
    let mut p = crate::TextPainter::new(font);
    let mut scene = framebind_render::scene::Scene::default();
    let ink = framebind_render::color::Rgba(0, 0, 0, 255);
    let before = decodes();
    for _ in 0..2 {
        p.draw(&mut scene, "O", (0.0, 40.0), 32.0, ink);
    }
    assert_eq!(decodes(), before + 1);
}

/// A strike as small as 1 ppem drawn at 100 px would scale a 100 px wide bitmap to 10,000 px:
/// past [`crate::colr::MAX_SIDE`], it is too big, before any buffer of that size.
#[test]
fn strikes_scaled_past_the_colour_side_are_refused() {
    use super::png::tests::fonts::SbixEntry;
    let o = latin_glyph('O');
    let wide = strike_png(100, 1, &solid(100, [1, 2, 3, 255]));
    let font = sbix_font(&[(1, &[SbixEntry::png(o, &wide)])]);
    let before = super::png::decodes();
    assert!(matches!(strike_at(&font, o, 100.0), Some(Raster::TooBig)));
    assert_eq!(super::png::decodes(), before, "not decoded");
    // 10 px is a scale of 10: 1,000 px wide, under the side.
    assert!(matches!(strike_at(&font, o, 10.0), Some(Raster::Color(b)) if b.w == 1000));
}

/// `CBLC` and `CBDT` holding "O" at 32 ppem with `bit_depth` and image format `format`.
fn cbdt_font(bit_depth: u8, format: u16, data: &[u8], (w, h): (u8, u8)) -> Font {
    use super::png::tests::fonts::{CbdtGlyph, cbdt_strike_of};
    use crate::test_support::with_table;
    let glyph = CbdtGlyph {
        glyph: latin_glyph('O'),
        data,
        w,
        h,
        bearing_x: 1,
        bearing_y: 2,
    };
    let (cblc, cbdt) = cbdt_strike_of(32, bit_depth, format, &[glyph]);
    let bytes = with_table(&with_table(&latin_bytes(), b"CBDT", &cbdt), b"CBLC", &cblc);
    Font::from_bytes(bytes, 0).expect("the font loads")
}

/// A strike of masks (8 bits a pixel) has no colour: the glyph is drawn from its outline.
#[test]
fn mask_strikes_draw_the_outline() {
    let font = cbdt_font(8, 1, &[255, 0, 0, 255], (2, 2));
    assert_eq!(font.color_format(), ColorFormat::Bitmap);
    let drawn = strike_at(&font, latin_glyph('O'), 32.0);
    assert!(
        matches!(drawn, Some(Raster::Grey(b)) if b.w > 4),
        "the outline"
    );
}

/// `EBDT` strikes are not read, even when the font is drawn as a strike font: here one of 32-bit
/// colour, which read-fonts reads from `EBDT` as from `CBDT`.
#[test]
fn ebdt_strikes_are_not_read() {
    use super::png::tests::fonts::{CbdtGlyph, cbdt_strike_of};
    use crate::test_support::with_table;
    let glyph = CbdtGlyph {
        glyph: latin_glyph('O'),
        data: &[0, 0, 255, 255],
        w: 1,
        h: 1,
        bearing_x: 0,
        bearing_y: 1,
    };
    let (mut eblc, mut ebdt) = cbdt_strike_of(32, 32, 1, &[glyph]);
    // Version 2.0, as `EBLC` and `EBDT` are.
    eblc[1] = 2;
    ebdt[1] = 2;
    let bytes = with_table(&with_table(&latin_bytes(), b"EBDT", &ebdt), b"EBLC", &eblc);
    let font = Font::from_bytes(bytes, 0).expect("the font loads");
    assert_eq!(font.color_format(), ColorFormat::Mono);
    let drawn = strike_at(&font, latin_glyph('O'), 32.0);
    assert!(
        matches!(drawn, Some(Raster::Grey(b)) if b.w > 4),
        "the outline"
    );
}

/// Uncompressed 32-bit colour must be exactly 4 bytes a pixel: a byte more or less is not
/// drawn, whatever read-fonts hands over.
#[test]
fn uncompressed_strikes_must_fill_their_size() {
    use super::strike::straight_rgba;
    let bgra = [1u8; 16];
    assert!(straight_rgba(&bgra, 2, 2).is_some());
    assert!(straight_rgba(&bgra[..15], 2, 2).is_none());
    assert!(straight_rgba(&[1u8; 17], 2, 2).is_none());
    // A font whose data runs 4 bytes past the size: read-fonts cuts it, and it draws.
    let mut longer = [10, 20, 30, 255].repeat(4);
    longer.extend([1, 2, 3, 4]);
    let font = cbdt_font(32, 1, &longer, (2, 2));
    let drawn = strike_at(&font, latin_glyph('O'), 32.0);
    assert!(matches!(drawn, Some(Raster::Color(b)) if b.data == [30, 20, 10, 255].repeat(4)));
}

/// Uncompressed 32-bit colour is premultiplied BGRA: it is drawn as straight RGBA, with its
/// bearings.
#[test]
fn uncompressed_strikes_are_unpremultiplied() {
    let bgra = [
        10, 20, 30, 255, 0, 64, 128, 128, 0, 0, 0, 0, 255, 255, 255, 255,
    ];
    let font = cbdt_font(32, 1, &bgra, (2, 2));
    let Some(Raster::Color(b)) = strike_at(&font, latin_glyph('O'), 32.0) else {
        panic!("drawn in colour");
    };
    assert_eq!((b.w, b.h, b.left, b.top), (2, 2, 1, 2));
    let want = [
        30, 20, 10, 255, 255, 128, 0, 128, 0, 0, 0, 0, 255, 255, 255, 255,
    ];
    assert_eq!(b.data, want);
}

/// An `sbix` entry of type `dupe` draws the PNG of the glyph it names.
#[test]
fn sbix_dupes_draw_their_glyph() {
    use super::png::tests::fonts::SbixEntry;
    let (o, i) = (latin_glyph('O'), latin_glyph('I'));
    let png = strike_png(3, 3, &solid(9, [0, 255, 0, 255]));
    let target = o.to_be_bytes();
    let dupe = SbixEntry {
        glyph: i,
        origin: (0, 0),
        kind: *b"dupe",
        data: &target,
    };
    let font = sbix_font(&[(32, &[SbixEntry::png(o, &png), dupe])]);
    let Some(Raster::Color(b)) = strike_at(&font, i, 32.0) else {
        panic!("I is drawn from O's bitmap");
    };
    assert_eq!(b.data, solid(9, [0, 255, 0, 255]));
}

/// A strike is chosen with the size truncated to whole pixels, as swash chose it: at 20.5 px the
/// strike of 20 ppem (red), scaled up, not the one of 26 (blue). Its size and place are pinned
/// from swash's output, which the strike path matched.
#[test]
fn strikes_are_chosen_by_the_whole_pixel_size() {
    use super::png::tests::fonts::SbixEntry;
    let o = latin_glyph('O');
    let (red, blue) = (
        strike_png(20, 20, &solid(400, [255, 0, 0, 255])),
        strike_png(26, 26, &solid(676, [0, 0, 255, 255])),
    );
    let font = sbix_font(&[
        (20, &[SbixEntry::png(o, &red)]),
        (26, &[SbixEntry::png(o, &blue)]),
    ]);
    // The pixel size, the colour at the centre, and the bitmap's (w, h, left, top).
    for (px, rgb, place) in [
        (20.5, [255, 0, 0], (20, 20, 0, 20)),
        (20.0, [255, 0, 0], (20, 20, 0, 20)),
        (21.0, [0, 0, 255], (21, 21, 0, 21)),
    ] {
        let Some(Raster::Color(b)) = strike_at(&font, o, px) else {
            panic!("drawn in colour at {px}");
        };
        let centre = ((b.h / 2 * b.w + b.w / 2) * 4) as usize;
        assert_eq!(b.data[centre..centre + 3], rgb, "{px} px");
        assert_eq!((b.w, b.h, b.left, b.top), place, "{px} px");
    }
}

/// Apple Color Emoji's `sbix` glyphs, whose vertical origin offset is 0, are lowered by 100 font
/// units at the strike's size, as swash lowered them: the Latin fixture (1,000 units per em)
/// named so draws its 32 ppem glyph with its top 3 px lower; another family, or an offset other
/// than 0, keeps it.
#[test]
fn apple_color_emoji_strikes_are_lowered() {
    use super::png::tests::fonts::{SbixEntry, sbix_strikes};
    use crate::test_support::latin_num_glyphs;
    let o = latin_glyph('O');
    let png = strike_png(8, 8, &solid(64, [1, 1, 1, 255]));
    let top = |family: &str, origin: (i16, i16)| {
        let entry = SbixEntry {
            origin,
            ..SbixEntry::png(o, &png)
        };
        let mut tables = tables(&latin_bytes());
        tables.retain(|t| &t.0 != b"name");
        tables.push((*b"name", name_table(family)));
        tables.push((
            *b"sbix",
            sbix_strikes(latin_num_glyphs(), &[(32, &[entry])]),
        ));
        let font = Font::from_bytes(font_of(tables), 0).expect("the font loads");
        let Some(Raster::Color(b)) = strike_at(&font, o, 32.0) else {
            panic!("drawn in colour");
        };
        (b.left, b.top)
    };
    assert_eq!(top("Apple Color Emoji", (0, 0)), (0, 8 - 3));
    assert_eq!(top("Apple Color Emojis", (0, 0)), (0, 8));
    assert_eq!(top("Apple Color Emoji", (2, 5)), (2, 5 + 8));
}

/// Whether a font is Apple Color Emoji is read from its `name` table once, not on every miss.
#[test]
fn the_apple_test_reads_the_name_table_once() {
    use super::png::tests::fonts::SbixEntry;
    let (o, i) = (latin_glyph('O'), latin_glyph('I'));
    let png = strike_png(8, 8, &solid(64, [1, 1, 1, 255]));
    let font = sbix_font(&[(32, &[SbixEntry::png(o, &png), SbixEntry::png(i, &png)])]);
    let before = crate::font::name_reads();
    for (glyph, px) in [(o, 32.0), (i, 32.0), (o, 16.0), (i, 20.0)] {
        assert!(matches!(
            strike_at(&font, glyph, px),
            Some(Raster::Color(_))
        ));
    }
    assert_eq!(crate::font::name_reads(), before + 1);
}

#[test]
fn a_panic_in_a_strike_retires_the_font() {
    let font = strike_fixture();
    let o = latin_glyph('O');
    assert!(matches!(strike_at(&font, o, 32.0), Some(Raster::Color(_))));
    // The strike's model call is the next one: it panics, inside the boundary.
    panic_on_call(0);
    assert!(strike_at(&font, o, 32.0).is_none());
    assert!(font.is_retired());
}

/// A contour the outline left open gets its closing verb: when the verb list is exactly full,
/// the push grows it, and the block it leaves is wiped like any other growth.
#[test]
fn the_closing_verb_wipes_the_block_growth_leaves() {
    let mut scratch = OutlineScratch::default();
    {
        let mut pen = scratch.pen();
        pen.move_to(1.0, 1.0);
        for i in 1..64 {
            pen.line_to(1.0 + (i % 8) as f32, 1.0 + (i % 5) as f32);
        }
    }
    let (lists, _) = crate::wrap::list_wipes();
    assert!(matches!(
        fill(&mut scratch, settings(17.0, 1024)),
        Drawn::Coverage(_) | Drawn::Blank
    ));
    let (after, _) = crate::wrap::list_wipes();
    assert_eq!(after - lists, 1, "the 64 verbs filled their block");
}

/// The room a large glyph needs in the grid outlines are filled in is not kept after it.
#[test]
fn a_large_glyph_leaves_no_large_grid() {
    let font = crate::test_support::latin_font();
    let mut scratch = OutlineScratch::default();
    let mut held_after = |px| {
        let settings = settings(px, 1024);
        let drawn =
            font.call(|model| outline::draw(model, latin_glyph('O'), settings, &mut scratch));
        assert!(matches!(drawn, Some(Drawn::Coverage(_))));
        scratch.held_bytes()
    };
    // The outline has as many points at every size. The first large glyph leaves 32 blocks of 104
    // bytes.
    let small = held_after(17.0);
    assert_eq!(held_after(400.0), small + 32 * 104);
    assert_eq!(held_after(17.0), small + 32 * 104);
    assert_eq!(held_after(400.0), small + 32 * 104);
}

/// Every premultiplied color under every alpha, in each place of four pixels and in what is left
/// over, against the division in whole numbers.
#[test]
fn straight_colors_are_rounded_whole_divisions() {
    let straight = |c: u8, a: u8| match u32::from(a) {
        0 => 0,
        a => ((u32::from(c) * 255 + a / 2) / a).min(255) as u8,
    };
    for a in 0..=255 {
        let mut pixels: Vec<u8> = (0..=255u8)
            .flat_map(|c| [c, c.wrapping_add(85), c.wrapping_mul(7), a])
            .chain([9, 1, 3, a, 0, 200, 30, a])
            .collect();
        let each: Vec<u8> = pixels
            .chunks(4)
            .flat_map(|p| [straight(p[0], a), straight(p[1], a), straight(p[2], a), a])
            .collect();
        super::unpremultiply(&mut pixels);
        assert_eq!(pixels, each, "alpha {a}");
    }
}
