use super::*;
use crate::test_support::{NOTO_EMOJI, noto_colrv1_bytes};

#[test]
fn budget_covers_real_emoji() {
    let bytes = noto_colrv1_bytes();
    let model = read_fonts::model::Font::new(bytes.clone(), 0).expect("model");
    let colr = super::super::glyph::colr_bytes(&model).expect("COLR");
    let font = crate::Font::from_bytes(bytes.clone(), 0).expect("font");
    let mut most = 0;
    for emoji in NOTO_EMOJI {
        let glyph = crate::shape(&font, emoji, 48.0)[0].id;
        let n = visits(colr, glyph, Root::Graph).expect("countable");
        println!("{emoji}: {n} paints");
        assert!(n > 1, "{emoji}");
        most = most.max(n);
    }
    // Far inside the budget.
    assert!(most * 4 <= MAX_PAINT_VISITS, "{most}");
}

#[test]
fn records_are_found_as_read_fonts_finds_them() {
    // read-fonts looks a base glyph up with the standard library's `binary_search_by` over
    // its records. On every list of up to 6 ids from 0 to 2 (sorted or not, with repeats),
    // the budget's search lands on the record that search lands on, or on none when it
    // finds none.
    for len in 0..=6u32 {
        for code in 0..3u32.pow(len) {
            let ids: Vec<u16> = (0..len).map(|i| (code / 3u32.pow(i) % 3) as u16).collect();
            let mut table = Vec::new();
            for &id in &ids {
                table.extend(id.to_be_bytes());
                table.extend([0u8; 4]);
            }
            for glyph in 0..3u16 {
                let ours = find_record(&table, 0, ids.len(), glyph).map(|at| at / 6);
                let std = ids.binary_search_by(|id| id.cmp(&glyph)).ok();
                assert_eq!(ours, std, "{ids:?} {glyph}");
            }
        }
    }
}
