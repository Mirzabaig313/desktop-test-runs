use read_fonts::model::Font as Model;

use super::*;
use crate::raster::outline::OutlineScratch;
use crate::test_support::{
    SOLID, colr_font_with, composite_bomb, glyph_over, latin_glyph, noto_colrv1_bytes,
    with_colr_patched,
};

mod charges;
mod hostile;
mod real;

fn model(bytes: &[u8]) -> Model {
    Model::new(bytes.to_vec(), 0).expect("model")
}

/// The glyph `c` maps to in `font`.
fn glyph_of(font: &Model, c: char) -> u16 {
    let glyph = font.charmap().map_unicode(c).expect("glyph");
    u16::try_from(glyph.to_u32()).expect("a 16-bit glyph")
}

/// Draws `glyph` of `bytes` at `px` from its paint graph, with fresh working memory.
fn draw_in(bytes: &[u8], glyph: u16, px: f32) -> ColrGlyph {
    draw(
        &model(bytes),
        glyph,
        px,
        &mut OutlineScratch::default(),
        Records::Graph,
    )
}

/// Draws `glyph` of `bytes` at `px` from its version 0 layers, with the working memory of
/// `scratch`.
fn draw_layers_in(bytes: &[u8], glyph: u16, px: f32, scratch: &mut OutlineScratch) -> ColrGlyph {
    draw(&model(bytes), glyph, px, scratch, Records::Layers)
}

/// Draws "O" of `bytes`.
fn draw_o(bytes: &[u8], px: f32) -> ColrGlyph {
    draw_in(bytes, latin_glyph('O'), px)
}

/// The paints a walk of `glyph` visits, when its budget allows them.
fn visits(colr: &[u8], glyph: u16, root: Root) -> Option<u64> {
    super::super::budget::count(colr, glyph, root).map(|walk| walk.paints)
}

#[test]
fn placement_rounds_outward_and_pads() {
    let b = BoundingBox {
        x_min: 10.0,
        y_min: -20.0,
        x_max: 1010.0,
        y_max: 900.0,
    };
    // 0.048 px per unit: x 0.48..48.48, y -0.96..43.2.
    let p = Placement::new(b, 0.048).expect("placed");
    assert_eq!(
        p,
        Placement {
            w: 51,
            h: 47,
            left: -1,
            top: 45
        }
    );
    let empty = BoundingBox {
        x_min: 5.0,
        y_min: 5.0,
        x_max: 5.0,
        y_max: 5.0,
    };
    assert_eq!(Placement::new(empty, 1.0), None);
    let nan = BoundingBox {
        x_min: f32::NAN,
        ..b
    };
    assert_eq!(Placement::new(nan, 1.0), None);
    assert_eq!(Placement::new(b, f32::INFINITY), None);
}

#[test]
fn painted_bounds_cover_the_clip_box() {
    let font = model(&noto_colrv1_bytes());
    let glyph = GlyphId::new(u32::from(glyph_of(&font, '\u{1F600}')));
    let color = font.color_glyphs().get(glyph).expect("a color glyph");
    let clip = color.clip_box().expect("Noto has clip boxes");
    let mut scratch = OutlineScratch::default();
    let work = ColorWork::of_glyph(32.0);
    let mut outlines = ModelOutlines::new(&font, &mut scratch, &work);
    let painted = painted_bounds(&color, &mut outlines, false)
        .ok()
        .flatten()
        .expect("outlines");
    // Noto's clip boxes are its outlines' bounds rounded out to a grid.
    let slack = 64.0;
    assert!(painted.x_min >= clip.x_min - 1.0 && painted.x_min <= clip.x_min + slack);
    assert!(painted.y_min >= clip.y_min - 1.0 && painted.y_min <= clip.y_min + slack);
    assert!(painted.x_max <= clip.x_max + 1.0 && painted.x_max >= clip.x_max - slack);
    assert!(painted.y_max <= clip.y_max + 1.0 && painted.y_max >= clip.y_max - slack);
}

/// A font whose "O" glyph has this COLRv1 paint graph (offsets relative to their own
/// paint, the first paint at the start of `paints`) and whose LayerList has `layers`
/// (offsets relative to the paint bytes start), with a one-color palette.
fn colr_font(paints: &[u8], layers: &[u32]) -> Vec<u8> {
    colr_font_with(&[(latin_glyph('O'), 0)], paints, layers, &[], &[])
}

#[test]
fn shared_subtree_bombs_fall_back_to_the_outline() {
    // A shallow graph draws.
    let bytes = colr_font(&composite_bomb(2), &[]);
    assert!(matches!(draw_o(&bytes, 32.0), ColrGlyph::Drawn { .. }));
    // 2^12 solids: over budget, so it is not drawn (the outline draws instead).
    let bytes = colr_font(&composite_bomb(12), &[]);
    assert!(matches!(draw_o(&bytes, 32.0), ColrGlyph::Failed));
    // 2^60 would never finish; it is refused just as fast.
    let bytes = colr_font(&composite_bomb(60), &[]);
    assert!(matches!(draw_o(&bytes, 32.0), ColrGlyph::Failed));
    // PaintColrLayers: each level is 255 layers of the next level, four levels deep.
    let levels = 4u32;
    let mut paints = glyph_over(&[1, 255, 0, 0, 0, 0]);
    let mut layers = Vec::new();
    for level in 1..=levels {
        let at = paints.len() as u32;
        if level < levels {
            paints.extend([1, 255]);
            paints.extend((level * 255).to_be_bytes());
        } else {
            paints.extend(SOLID);
        }
        layers.extend(std::iter::repeat_n(at, 255));
    }
    let bytes = colr_font(&paints, &layers);
    assert!(matches!(draw_o(&bytes, 32.0), ColrGlyph::Failed));
    // A glyph that paints itself (PaintColrGlyph of its own id): a cycle, refused.
    let o = latin_glyph('O');
    let mut paints = vec![11];
    paints.extend(o.to_be_bytes());
    let bytes = colr_font(&glyph_over(&paints), &[]);
    let font = model(&bytes);
    assert_eq!(
        visits(colr_bytes(&font).expect("COLR"), o, Root::Graph),
        None
    );
    assert!(matches!(draw_o(&bytes, 32.0), ColrGlyph::Failed));
}

#[test]
fn a_bomb_under_paint_glyph2_is_counted() {
    // PaintGlyph2 (format 33, a 24-bit glyph id) over a composite bomb: read-fonts walks
    // under it, so the budget must count what is under it too.
    let o = latin_glyph('O');
    let mut paints = vec![33, 0, 0, 7, 0];
    paints.extend(o.to_be_bytes());
    let shallow = [paints.clone(), composite_bomb(2)].concat();
    assert!(matches!(
        draw_o(&colr_font(&shallow, &[]), 32.0),
        ColrGlyph::Drawn { .. }
    ));
    let bomb = [paints, composite_bomb(14)].concat();
    let bytes = colr_font(&bomb, &[]);
    let font = model(&bytes);
    assert_eq!(
        visits(colr_bytes(&font).expect("COLR"), o, Root::Graph),
        None
    );
    assert!(matches!(draw_o(&bytes, 32.0), ColrGlyph::Failed));
}

#[test]
fn a_paint_error_falls_back_to_the_outline() {
    // PaintColrLayers of two layers where the LayerList holds one: read-fonts paints the
    // first (a red "O") and then stops with an error. A glyph cut short is not drawn.
    let mut paints = vec![1, 2, 0, 0, 0, 0];
    let layer = paints.len() as u32;
    paints.extend(glyph_over(&SOLID));
    let bytes = colr_font(&paints, &[layer]);
    let font = model(&bytes);
    let o = GlyphId::new(u32::from(latin_glyph('O')));
    let glyph = font.color_glyphs().get(o).expect("a color glyph");
    assert!(
        glyph.paint(&mut NoPaint).is_err(),
        "read-fonts stops with an error"
    );
    // The bounds pass meets the error first (the font has no clip list) ...
    assert!(matches!(draw_o(&bytes, 32.0), ColrGlyph::Failed));
    let mut scratch = OutlineScratch::default();
    let work = ColorWork::of_glyph(32.0);
    let mut outlines = ModelOutlines::new(&font, &mut scratch, &work);
    assert!(painted_bounds(&glyph, &mut outlines, false).is_err());
    // ... and the painting does too, given a box: the red "O" it painted is not drawn.
    let placed = Placement {
        w: 40,
        h: 40,
        left: 0,
        top: 36,
    };
    let palette = font.palettes().get(0).expect("palette 0").colors();
    let scale = 32.0 / f32::from(font.units_per_em());
    let painted = paint(&glyph, &placed, scale, 1, palette, &mut outlines);
    assert!(matches!(painted, ColrGlyph::Failed), "{painted:?}");
    // With one layer it draws.
    let mut whole = vec![1, 1, 0, 0, 0, 0];
    whole.extend(glyph_over(&SOLID));
    assert!(matches!(
        draw_o(&colr_font(&whole, &[layer]), 32.0),
        ColrGlyph::Drawn { .. }
    ));
}

/// A sink that paints nothing.
struct NoPaint;

impl PaintSink for NoPaint {
    fn push_transform(&mut self, _: Matrix<f32>) {}
    fn pop_transform(&mut self) {}
    fn push_clip_glyph(&mut self, _: GlyphId) {}
    fn push_clip_box(&mut self, _: BoundingBox<f32>) {}
    fn pop_clip(&mut self) {}
    fn fill(&mut self, _: read_fonts::model::glyph::color::Brush<'_>) {}
    fn push_layer(&mut self, _: CompositeMode) {}
}

#[test]
fn the_budget_reads_the_record_read_fonts_paints() {
    let o = latin_glyph('O');
    // Two cheap graphs, then a bomb, all for "O": read-fonts' search (the standard
    // library's binary search) settles on the last of equal records.
    let cheap = composite_bomb(1);
    let bomb = composite_bomb(14);
    let mut paints = cheap.clone();
    paints.extend(&bomb);
    let bomb_at = cheap.len() as u32;
    let dup = colr_font_with(&[(o, 0), (o, 0), (o, bomb_at)], &paints, &[], &[], &[]);
    assert!(matches!(draw_o(&dup, 32.0), ColrGlyph::Failed));
    // The cheap graph alone, by the same search, draws.
    let one = colr_font_with(&[(o, 0), (o, 0), (o, 0)], &paints, &[], &[], &[]);
    assert!(matches!(draw_o(&one, 32.0), ColrGlyph::Drawn { .. }));
    // An unsorted list: the search lands where read-fonts' does, on the bomb.
    let unsorted = colr_font_with(&[(o, 0), (o - 1, 0), (o, bomb_at)], &paints, &[], &[], &[]);
    assert!(matches!(draw_o(&unsorted, 32.0), ColrGlyph::Failed));
    // The other way round: the bomb is the record read-fonts does not paint, and the
    // glyph draws.
    let skipped = colr_font_with(&[(o, bomb_at), (o, 0), (o, 0)], &paints, &[], &[], &[]);
    assert!(matches!(draw_o(&skipped, 32.0), ColrGlyph::Drawn { .. }));
    // A version 0 glyph with two records, none and then 4,000 layers: the count is that of
    // the record read-fonts paints, and the other way round too.
    let i = latin_glyph('I');
    let layers = vec![(o, 0u16); 4_000];
    let counted = |records: &[(u16, u16, u16)]| {
        let bytes = colr_font_with(&[(o, 0)], &SOLID, &[], records, &layers);
        let font = model(&bytes);
        let color = font
            .color_glyphs()
            .get(GlyphId::new(u32::from(i)))
            .expect("layers");
        let painted = color_layers(&color);
        let raw = colr_bytes(&font).expect("COLR");
        (painted, visits(raw, i, Root::Layers))
    };
    assert_eq!(counted(&[(i, 0, 0), (i, 0, 4_000)]), (4_000, Some(4_000)));
    assert_eq!(counted(&[(i, 0, 4_000), (i, 0, 0)]), (0, Some(0)));
}

/// How many layers read-fonts paints for a version 0 glyph.
fn color_layers(color: &ColorGlyph<'_>) -> u64 {
    struct Layers(u64);
    impl PaintSink for Layers {
        fn push_transform(&mut self, _: Matrix<f32>) {}
        fn pop_transform(&mut self) {}
        fn push_clip_glyph(&mut self, _: GlyphId) {}
        fn push_clip_box(&mut self, _: BoundingBox<f32>) {}
        fn pop_clip(&mut self) {}
        fn fill(&mut self, _: Brush<'_>) {
            self.0 += 1;
        }
        fn push_layer(&mut self, _: CompositeMode) {}
    }
    let mut sink = Layers(0);
    color.paint(&mut sink).expect("painted");
    sink.0
}

#[test]
fn the_count_follows_the_record_read_fonts_paints() {
    // "O" has a version 1 record whose paint lies past the table and a version 0 record of
    // 4,000 layers: read-fonts paints the layers, and the budget counts them, not the paint
    // graph.
    let o = latin_glyph('O');
    let layers = vec![(o, 0u16); 4_000];
    let bytes = colr_font_with(&[(o, 0x00FF_FFFF)], &[], &[], &[(o, 0, 4_000)], &layers);
    let font = model(&bytes);
    let color = font
        .color_glyphs()
        .get(GlyphId::new(u32::from(o)))
        .expect("a color glyph");
    assert_eq!(color.version(), ColorVersion::V0);
    let raw = colr_bytes(&font).expect("COLR");
    assert_eq!(visits(raw, o, Root::Layers), Some(4_000));
    assert_eq!(visits(raw, o, Root::Graph), Some(0));
}

#[test]
fn colr_layers_without_a_layer_list_paint_nothing_more() {
    // PaintColrLayers with 255 layers but no LayerList: there is no layer to walk, and the
    // count must not read the table's start as one.
    let paints = glyph_over(&[1, 255, 0, 0, 0, 0]);
    let bytes = colr_font(&paints, &[]);
    let font = model(&bytes);
    let colr = colr_bytes(&font).expect("COLR");
    assert_eq!(visits(colr, latin_glyph('O'), Root::Graph), Some(2));
}

#[test]
fn large_glyphs_get_a_smaller_paint_budget() {
    // About 770 paints: fine at 32 px, too many passes over a 600 px canvas.
    let bytes = colr_font(&composite_bomb(8), &[]);
    assert!(matches!(draw_o(&bytes, 32.0), ColrGlyph::Drawn { .. }));
    assert!(matches!(draw_o(&bytes, 600.0), ColrGlyph::Failed));
}

#[test]
fn draws_or_says_why_not() {
    let bytes = noto_colrv1_bytes();
    let font = model(&bytes);
    let glyph = glyph_of(&font, '\u{1F600}');
    let ColrGlyph::Drawn { w, h, rgba, .. } = draw_in(&bytes, glyph, 48.0) else {
        panic!("drawn");
    };
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    // The joiner has no paint record.
    let zwj = glyph_of(&font, '\u{200D}');
    assert!(matches!(draw_in(&bytes, zwj, 48.0), ColrGlyph::NotColor));
    // A size whose box is over the largest canvas allocates nothing.
    assert!(matches!(draw_in(&bytes, glyph, 2000.0), ColrGlyph::TooBig));
    assert!(matches!(
        draw_in(&bytes, glyph, f32::NAN),
        ColrGlyph::Failed
    ));
    assert!(matches!(draw_in(&bytes, glyph, 0.0), ColrGlyph::Failed));
    // A clip list offset past the table's end: the clip list does not read, so the glyph's
    // box is not known.
    let broken = with_colr_patched(&bytes, |colr| {
        colr[22..26].copy_from_slice(&0xFFFF_FFF0u32.to_be_bytes());
    });
    assert!(matches!(draw_in(&broken, glyph, 48.0), ColrGlyph::Failed));
    // A font with no `COLR` table cannot be drawn in color.
    let plain = crate::test_support::latin_bytes();
    assert!(matches!(
        draw_in(&plain, latin_glyph('O'), 48.0),
        ColrGlyph::Failed
    ));
}

#[test]
fn a_drawn_glyphs_debug_shows_sizes_only() {
    // No pixel and no bearing: the size, and the pixels' length.
    let drawn = ColrGlyph::Drawn {
        w: 2,
        h: 1,
        left: -4,
        top: 9,
        rgba: vec![0xCD; 8],
    };
    assert_eq!(format!("{drawn:?}"), "Drawn { w: 2, h: 1, len: 8, .. }");
    assert_eq!(format!("{:?}", ColrGlyph::NotColor), "NotColor");
    assert_eq!(format!("{:?}", ColrGlyph::TooBig), "TooBig");
    assert_eq!(format!("{:?}", ColrGlyph::Failed), "Failed");
    let placement = Placement {
        w: 7,
        h: 5,
        left: -2,
        top: 6,
    };
    assert_eq!(format!("{placement:?}"), "Placement { w: 7, h: 5, .. }");
}

#[test]
fn a_spent_budget_draws_no_more_outlines() {
    let font = model(&crate::test_support::latin_bytes());
    let o = GlyphId::new(u32::from(latin_glyph('O')));
    let mut scratch = OutlineScratch::default();
    let bounds = |work: &ColorWork, scratch: &mut OutlineScratch| {
        let mut sink = ControlBoundsSink::new();
        let found = ModelOutlines::new(&font, scratch, work).outline(o, &mut sink);
        (matches!(found, OutlineFound::Drawn), sink.bounding_box())
    };
    let work = ColorWork::new(u64::MAX, 0);
    assert!(bounds(&work, &mut scratch).0);
    let one = u64::MAX - work.outlines.left();
    // A budget for ten: ten are drawn, and of the eleventh no point is.
    let work = ColorWork::new(11 * one - 1, 0);
    for _ in 0..10 {
        assert!(bounds(&work, &mut scratch).0);
    }
    assert_eq!(bounds(&work, &mut scratch), (false, None));
}

/// A font whose "I" has a version 0 record of `layers` layers of `layer`, each in palette color
/// 0, and whose "O" has a version 1 paint graph, in a version 1 table with no clip list.
fn layered_font(layer: u16, layers: u16) -> Vec<u8> {
    let i = latin_glyph('I');
    colr_font_with(
        &[(latin_glyph('O'), 0)],
        &glyph_over(&SOLID),
        &[],
        &[(i, 0, layers)],
        &vec![(layer, 0); usize::from(layers)],
    )
}

#[test]
fn version_0_layers_count_against_the_budget() {
    let i = latin_glyph('I');
    let count = |layers| {
        let font = model(&layered_font(latin_glyph('O'), layers));
        visits(colr_bytes(&font).expect("COLR"), i, Root::Layers)
    };
    assert_eq!(count(4_096), Some(4_096));
    assert_eq!(count(4_097), None);
    assert_eq!(count(65_535), None);
}

#[test]
fn a_layer_bomb_is_refused_before_any_outline() {
    // 65,535 layers and no clip list: the bounds pass would run first. The glyph is refused
    // before it, and no outline is drawn.
    let i = latin_glyph('I');
    let mut scratch = OutlineScratch::default();
    let bomb = layered_font(latin_glyph('O'), 65_535);
    let drawn = draw_layers_in(&bomb, i, 32.0, &mut scratch);
    assert!(matches!(drawn, ColrGlyph::Failed), "{drawn:?}");
    assert_eq!(scratch.memory_len(), 0, "an outline was drawn");
    // Three layers draw, and drawing them uses the working memory.
    let three = layered_font(latin_glyph('O'), 3);
    let drawn = draw_layers_in(&three, i, 32.0, &mut scratch);
    assert!(matches!(drawn, ColrGlyph::Drawn { .. }), "{drawn:?}");
    assert!(scratch.memory_len() > 0);
}

#[test]
fn the_bounds_pass_stops_at_the_call_budget() {
    // 65,535 layers of the space, whose outline has no point: the outline budget never stops
    // the pass. read-fonts fills each layer with three calls (clip, fill, pop), so the call
    // budget stops it after about a third of that many outlines.
    let i = GlyphId::new(u32::from(latin_glyph('I')));
    let bytes = layered_font(latin_glyph(' '), 65_535);
    let font = model(&bytes);
    let color = font
        .color_glyphs()
        .get_with_version(i, ColorVersion::V0)
        .expect("layers");
    let mut scratch = OutlineScratch::default();
    let work = ColorWork::of_glyph(32.0);
    let mut outlines = ModelOutlines::new(&font, &mut scratch, &work);
    assert!(painted_bounds(&color, &mut outlines, true).is_err());
    let most = super::super::MAX_PAINT_CALLS.div_ceil(3);
    assert!(
        outlines.asked <= most as usize,
        "{} outlines",
        outlines.asked
    );
    // Within the budget the pass ends, and finds no outline point.
    let bytes = layered_font(latin_glyph(' '), 100);
    let font = model(&bytes);
    let color = font
        .color_glyphs()
        .get_with_version(i, ColorVersion::V0)
        .expect("layers");
    let work = ColorWork::of_glyph(32.0);
    let mut outlines = ModelOutlines::new(&font, &mut scratch, &work);
    assert!(matches!(
        painted_bounds(&color, &mut outlines, true),
        Ok(None)
    ));
    assert_eq!(outlines.asked, 100);
}

#[test]
fn the_layers_path_paints_either_version() {
    let (o, i) = (latin_glyph('O'), latin_glyph('I'));
    let mut scratch = OutlineScratch::default();
    // "O" has only a paint graph, "I" only layers: each is painted from the record it has.
    let bytes = layered_font(o, 1);
    let layered = draw_layers_in(&bytes, o, 32.0, &mut scratch);
    assert!(matches!(layered, ColrGlyph::Drawn { .. }), "{layered:?}");
    let layered = draw_layers_in(&bytes, i, 32.0, &mut scratch);
    assert!(matches!(layered, ColrGlyph::Drawn { .. }), "{layered:?}");
    // A glyph with neither is no color glyph.
    let plain = draw_layers_in(&bytes, latin_glyph('H'), 32.0, &mut scratch);
    assert!(matches!(plain, ColrGlyph::NotColor), "{plain:?}");
    // A font with layers and no `CPAL`, and one with no `COLR`: a strike font's layers are an
    // optional source, so neither has a color glyph there.
    let colr = crate::test_support::colr_table(0, &[(o, &[(o, 0xFFFF)])]);
    let no_cpal =
        crate::test_support::with_table(&crate::test_support::latin_bytes(), b"COLR", &colr);
    for bytes in [no_cpal, crate::test_support::latin_bytes()] {
        let drawn = draw_layers_in(&bytes, o, 32.0, &mut scratch);
        assert!(matches!(drawn, ColrGlyph::NotColor), "{drawn:?}");
    }
}

#[test]
fn an_unreadable_paint_falls_to_layers() {
    let i = latin_glyph('I');
    let mut scratch = OutlineScratch::default();
    // "I" has a version 1 record whose paint lies past the table, and one version 0 layer.
    let with_layers =
        crate::test_support::colr_font_with(&[(i, 0x00FF_FFFF)], &[], &[], &[(i, 0, 1)], &[(i, 0)]);
    let drawn = draw_layers_in(&with_layers, i, 32.0, &mut scratch);
    assert!(matches!(drawn, ColrGlyph::Drawn { .. }), "{drawn:?}");
    // With no layers behind it the `Layers` source has no color glyph (the outline is drawn),
    // where the paint graph source calls the record a broken color glyph.
    let alone = crate::test_support::colr_font_with(&[(i, 0x00FF_FFFF)], &[], &[], &[], &[]);
    let drawn = draw_layers_in(&alone, i, 32.0, &mut scratch);
    assert!(matches!(drawn, ColrGlyph::NotColor), "{drawn:?}");
    let drawn = draw_in(&alone, i, 32.0);
    assert!(matches!(drawn, ColrGlyph::Failed), "{drawn:?}");
}

#[test]
fn version_0_glyphs_that_cover_nothing_are_blank() {
    // As swash drew them: a record of no layers, and layers whose outline has no point.
    let i = latin_glyph('I');
    let mut scratch = OutlineScratch::default();
    for bytes in [
        layered_font(latin_glyph('O'), 0),
        layered_font(latin_glyph(' '), 3),
    ] {
        let drawn = draw_layers_in(&bytes, i, 32.0, &mut scratch);
        assert!(matches!(drawn, ColrGlyph::Blank), "{drawn:?}");
    }
}

#[test]
fn version_0_placement_rounds_as_swash() {
    // At 1/16 px a unit: x 0.5..48.5 and y -1.5..43.5 px. swash takes the left rounded down
    // and the size rounded up, and the bottom rounded up, with no padding.
    let b = BoundingBox {
        x_min: 8.0,
        y_min: -24.0,
        x_max: 776.0,
        y_max: 696.0,
    };
    let p = Placement::of_layers(b, 0.0625).expect("placed");
    assert_eq!(
        p,
        Placement {
            w: 48,
            h: 45,
            left: 0,
            top: 44
        }
    );
    let nan = BoundingBox {
        x_min: f32::NAN,
        ..b
    };
    assert_eq!(Placement::of_layers(nan, 1.0), None);
    assert_eq!(Placement::of_layers(b, f32::INFINITY), None);
}

#[test]
fn layers_never_read_the_clip_list() {
    // A clip list offset past the table: "O"'s paint graph has no known box, while "I"'s
    // layers, which read-fonts never clips, still draw.
    let (o, i) = (latin_glyph('O'), latin_glyph('I'));
    let broken = with_colr_patched(&layered_font(o, 1), |colr| {
        colr[22..26].copy_from_slice(&0xFFFF_FFF0u32.to_be_bytes());
    });
    assert!(matches!(draw_in(&broken, o, 32.0), ColrGlyph::Failed));
    let mut scratch = OutlineScratch::default();
    let layered = draw_layers_in(&broken, i, 32.0, &mut scratch);
    assert!(matches!(layered, ColrGlyph::Drawn { .. }), "{layered:?}");
}

#[test]
fn a_colour_glyph_as_a_layer_is_its_outline() {
    // "I"'s one layer is "O". With "O" a colour glyph of its own (a paint graph) the layer is
    // still "O"'s plain outline in palette color 0: the same pixels as when "O" is not.
    let (o, i) = (latin_glyph('O'), latin_glyph('I'));
    let mut scratch = OutlineScratch::default();
    let colour = draw_layers_in(&layered_font(o, 1), i, 32.0, &mut scratch);
    let plain = colr_font_with(&[], &[], &[], &[(i, 0, 1)], &[(o, 0)]);
    let plain = draw_layers_in(&plain, i, 32.0, &mut scratch);
    let (ColrGlyph::Drawn { rgba: a, w, h, .. }, ColrGlyph::Drawn { rgba: b, .. }) =
        (colour, plain)
    else {
        panic!("both draw");
    };
    assert!(a == b, "the layer is drawn as the plain outline");
    // One solid color: every pixel is red, at some coverage.
    let opaque = a.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).count();
    assert!(opaque > 0 && opaque < (w * h) as usize);
    assert!(a.as_chunks::<4>().0.iter().all(|p| p[1] == 0 && p[2] == 0));
}

/// A colour glyph is filled in the grid the scratch keeps, and leaves it no larger than text does and
/// all zeros, drawn or not.
#[test]
fn the_grid_goes_back_to_the_scratch() {
    let font = model(&noto_colrv1_bytes());
    let glyph = glyph_of(&font, '\u{1F600}');
    let mut scratch = OutlineScratch::default();
    let mut held_after = |px: f32, units: u64| {
        let work = ColorWork::new(units, u64::MAX);
        let drawn = draw_within(&font, glyph, px, &mut scratch, Records::Graph, &work);
        let is_drawn = matches!(drawn, ColrGlyph::Drawn { .. });
        (is_drawn, scratch.grid().held_bytes())
    };
    let (is_drawn, held) = held_after(48.0, u64::MAX);
    assert!(is_drawn && held > 0);
    assert_eq!(held_after(500.0, u64::MAX), (true, held));
    assert_eq!(held_after(48.0, 5_000), (false, held));
    // The next glyph starts on zeros: it is what a fresh grid gives.
    let draw_with = |scratch: &mut OutlineScratch| {
        let drawn = draw(&font, glyph, 48.0, scratch, Records::Graph);
        let ColrGlyph::Drawn { rgba, .. } = drawn else {
            panic!("drawn");
        };
        rgba
    };
    assert!(draw_with(&mut scratch) == draw_with(&mut OutlineScratch::default()));
}
