use super::*;
use crate::test_support::{
    SOLID, colr_font_with, composite_bomb, glyph_over, noto_colrv1_bytes, with_colr_patched,
};

fn face_glyph(bytes: &[u8], c: char) -> (Face<'_>, GlyphId) {
    let face = Face::parse(bytes, 0).expect("face");
    let glyph = face.glyph_index(c).expect("glyph");
    (face, glyph)
}

#[test]
fn placement_rounds_outward_and_pads() {
    let b = ClipBox {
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
    let empty = ClipBox {
        x_min: 5.0,
        y_min: 5.0,
        x_max: 5.0,
        y_max: 5.0,
    };
    assert_eq!(Placement::new(empty, 1.0), None);
    let nan = ClipBox {
        x_min: f32::NAN,
        ..b
    };
    assert_eq!(Placement::new(nan, 1.0), None);
    assert_eq!(Placement::new(b, f32::INFINITY), None);
}

#[test]
fn painted_bounds_cover_the_clip_box() {
    let bytes = noto_colrv1_bytes();
    let (face, glyph) = face_glyph(&bytes, '\u{1F600}');
    let clip = face
        .tables()
        .colr
        .expect("colr")
        .clip_box(glyph, face.variation_coordinates())
        .expect("Noto has clip boxes");
    let painted = painted_bounds(&face, glyph).expect("outlines");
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
fn colr_font(paints: &[u8], layers: &[u32]) -> (Vec<u8>, GlyphId) {
    let o = crate::test_support::latin_glyph('O');
    let font = colr_font_with(&[(o, 0)], paints, layers, &[], &[]);
    (font, GlyphId(o))
}

#[test]
fn shared_subtree_bombs_fall_back_to_the_outline() {
    // A shallow graph draws.
    let (bytes, o) = colr_font(&composite_bomb(2), &[]);
    let face = Face::parse(&bytes, 0).expect("face");
    assert!(matches!(draw(&face, o, 32.0), ColrGlyph::Drawn { .. }));
    // 2^12 solids: over budget, so it is not drawn (the outline draws instead).
    let (bytes, o) = colr_font(&composite_bomb(12), &[]);
    let face = Face::parse(&bytes, 0).expect("face");
    assert!(matches!(draw(&face, o, 32.0), ColrGlyph::Failed));
    // 2^60 would never finish; it is refused just as fast.
    let (bytes, o) = colr_font(&composite_bomb(60), &[]);
    let face = Face::parse(&bytes, 0).expect("face");
    assert!(matches!(draw(&face, o, 32.0), ColrGlyph::Failed));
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
    let (bytes, o) = colr_font(&paints, &layers);
    let face = Face::parse(&bytes, 0).expect("face");
    assert!(matches!(draw(&face, o, 32.0), ColrGlyph::Failed));
    // A glyph that paints itself (PaintColrGlyph of its own id): a cycle, refused.
    let mut paints = vec![11];
    paints.extend(o.0.to_be_bytes());
    let (bytes, o) = colr_font(&glyph_over(&paints), &[]);
    let face = Face::parse(&bytes, 0).expect("face");
    let colr = face
        .raw_face()
        .table(ttf_parser::Tag::from_bytes(b"COLR"))
        .expect("COLR");
    assert_eq!(super::super::budget::visits(colr, o), None);
    assert!(matches!(draw(&face, o, 32.0), ColrGlyph::Failed));
}

/// Draws "O" of `bytes`.
fn draw_o(bytes: &[u8], px: f32) -> ColrGlyph {
    let face = Face::parse(bytes, 0).expect("face");
    draw(&face, GlyphId(crate::test_support::latin_glyph('O')), px)
}

#[test]
fn the_budget_reads_the_record_ttf_parser_paints() {
    let o = crate::test_support::latin_glyph('O');
    // Two cheap graphs, then a bomb, all for "O": ttf-parser's search settles on the
    // last of equal records.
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
    // An unsorted list: the search lands where ttf-parser's does, on the bomb.
    let unsorted = colr_font_with(&[(o, 0), (o - 1, 0), (o, bomb_at)], &paints, &[], &[], &[]);
    assert!(matches!(draw_o(&unsorted, 32.0), ColrGlyph::Failed));
    // PaintColrGlyph of a version 0 glyph with two records: none, then 65,535 layers.
    let i = crate::test_support::latin_glyph('I');
    let mut paints = vec![11];
    paints.extend(i.to_be_bytes());
    let layers = vec![(o, 0u16); 65_535];
    let v0 = colr_font_with(
        &[(o, 0)],
        &glyph_over(&paints),
        &[],
        &[(i, 0, 0), (i, 0, 65_535)],
        &layers,
    );
    assert!(matches!(draw_o(&v0, 32.0), ColrGlyph::Failed));
}

#[test]
fn colr_layers_without_a_layer_list_paint_nothing_more() {
    // PaintColrLayers with 255 layers but no LayerList: ttf-parser finds no layer, and
    // the count must not read the table's start as one.
    let paints = glyph_over(&[1, 255, 0, 0, 0, 0]);
    let (bytes, o) = colr_font(&paints, &[]);
    let face = Face::parse(&bytes, 0).expect("face");
    let colr = face
        .raw_face()
        .table(ttf_parser::Tag::from_bytes(b"COLR"))
        .expect("COLR");
    assert_eq!(super::super::budget::visits(colr, o), Some(2));
}

#[test]
fn large_glyphs_get_a_smaller_paint_budget() {
    // About 2,000 paints: fine at 32 px, too many passes over a 600 px canvas.
    let (bytes, _) = colr_font(&composite_bomb(10), &[]);
    assert!(matches!(draw_o(&bytes, 32.0), ColrGlyph::Drawn { .. }));
    assert!(matches!(draw_o(&bytes, 600.0), ColrGlyph::Failed));
}

#[test]
fn draws_or_says_why_not() {
    let bytes = noto_colrv1_bytes();
    let (face, glyph) = face_glyph(&bytes, '\u{1F600}');
    let ColrGlyph::Drawn { w, h, rgba, .. } = draw(&face, glyph, 48.0) else {
        panic!("drawn");
    };
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    // The joiner has no paint record.
    let (face, zwj) = face_glyph(&bytes, '\u{200D}');
    assert!(matches!(draw(&face, zwj, 48.0), ColrGlyph::NotColor));
    // A size whose box is over the largest canvas allocates nothing.
    assert!(matches!(draw(&face, glyph, 2000.0), ColrGlyph::TooBig));
    assert!(matches!(draw(&face, glyph, f32::NAN), ColrGlyph::Failed));
    assert!(matches!(draw(&face, glyph, 0.0), ColrGlyph::Failed));
    // A clip list offset past the table's end: ttf-parser reads none of it.
    let broken = with_colr_patched(&bytes, |colr| {
        colr[22..26].copy_from_slice(&0xFFFF_FFF0u32.to_be_bytes());
    });
    let (face, glyph) = face_glyph(&broken, '\u{1F600}');
    assert!(matches!(draw(&face, glyph, 48.0), ColrGlyph::Failed));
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
