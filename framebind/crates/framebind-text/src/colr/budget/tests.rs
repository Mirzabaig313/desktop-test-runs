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
        let n = count(colr, glyph, Root::Graph).expect("countable").paints;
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

#[test]
fn stops_and_deltas_are_counted() {
    use crate::test_support::{colr_font_with, latin_glyph};
    // A PaintVarLinearGradient: its color line at 24, six coordinates, a delta index; the line
    // is an extend mode, then its count of stops.
    let mut paints = vec![5, 0, 0, 24];
    paints.extend([0; 20]);
    paints.extend([0, 0x12, 0x34]);
    let walk = |paints: &[u8]| {
        let bytes = colr_font_with(&[(latin_glyph('O'), 0)], paints, &[], &[], &[]);
        let model = read_fonts::model::Font::new(bytes, 0).expect("model");
        let colr = super::super::glyph::colr_bytes(&model).expect("COLR");
        count(colr, latin_glyph('O'), Root::Graph).expect("countable")
    };
    let stops = 0x1234;
    let one = Walk {
        paints: 1,
        stops,
        deltas: 6 + 2 * stops,
    };
    assert_eq!(walk(&paints), one);
    // As both sides of a PaintComposite it is walked twice.
    let mut both = vec![32, 0, 0, 8, 3, 0, 0, 8];
    both.extend(&paints);
    let twice = Walk {
        paints: 3,
        stops: 2 * stops,
        deltas: 2 * one.deltas,
    };
    assert_eq!(walk(&both), twice);
    // 60 a paint and 8 a stop; at a location of its own, 2 for each of the 64 regions a delta may
    // name.
    let walk = Walk {
        paints: 3,
        stops: 5,
        deltas: 7,
    };
    assert_eq!(walk.work(&[], false), 220);
    assert_eq!(walk.work(&[], true), 220 + 7 * 128);
    // Past the 128 regions read-fonts keeps, a region costs that again for each of its axes: here 3,
    // in a store at 34 whose regions are 8 bytes in.
    let store = |regions: u8| {
        let mut colr = vec![0; 34];
        colr[33] = 34;
        colr.extend([0, 1, 0, 0, 0, 8, 0, 0, 0, 3, 0, regions]);
        colr
    };
    assert_eq!(walk.work(&store(128), true), 220 + 7 * 128);
    assert_eq!(walk.work(&store(129), true), 220 + 7 * 512);
}

/// A paint used twice is counted each time the walk goes to it, as deep as it then lies.
#[test]
fn a_shared_paint_is_counted_where_it_lies() {
    use crate::test_support::{colr_font_with, latin_glyph};
    // A PaintComposite whose backdrop is a chain of PaintTranslates down to a PaintSolid, 8 bytes
    // a link, and whose source is the last link.
    let walk = |links: usize| {
        let last = 8 + 8 * (links - 1);
        let mut paints = vec![32, 0, (last >> 8) as u8, last as u8, 3, 0, 0, 8];
        paints.extend([14, 0, 0, 8, 0, 0, 0, 0].repeat(links));
        paints.extend([2, 0, 0, 0x40, 0]);
        let bytes = colr_font_with(&[(latin_glyph('O'), 0)], &paints, &[], &[], &[]);
        let model = read_fonts::model::Font::new(bytes, 0).expect("model");
        let colr = super::super::glyph::colr_bytes(&model).expect("COLR");
        count(colr, latin_glyph('O'), Root::Graph).map(|walk| walk.paints)
    };
    // The root; every link and the solid; the last link and the solid.
    assert_eq!(walk(10), Some(1 + 11 + 2));
    // The root, 62 links and the solid are the 64 levels read-fonts walks.
    assert_eq!(walk(62), Some(1 + 63 + 2));
    assert_eq!(walk(63), None);
}
