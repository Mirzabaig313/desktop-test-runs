use super::*;
use crate::test_support::{NOTO_EMOJI, noto_colrv1_bytes};

#[test]
fn budget_covers_real_emoji() {
    let bytes = noto_colrv1_bytes();
    let face = ttf_parser::Face::parse(&bytes, 0).expect("face");
    let colr = face
        .raw_face()
        .table(ttf_parser::Tag::from_bytes(b"COLR"))
        .expect("COLR");
    let font = crate::Font::from_bytes(bytes.clone(), 0).expect("font");
    let mut most = 0;
    for emoji in NOTO_EMOJI {
        let glyph = GlyphId(crate::shape(&font, emoji, 48.0)[0].id);
        let n = visits(colr, glyph).expect("countable");
        println!("{emoji}: {n} paints");
        assert!(n > 1, "{emoji}");
        most = most.max(n);
    }
    // Far inside the budget.
    assert!(most * 4 <= MAX_PAINT_VISITS, "{most}");
}
