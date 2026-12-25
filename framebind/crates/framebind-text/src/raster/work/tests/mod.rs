pub(crate) mod fonts;
pub(crate) mod hostile;
mod oracle;
mod times;

use read_fonts::model::glyph::outline::ControlBoundsSink;

use super::*;
use crate::font::{ColorFormat, Font};
use crate::raster::Raster;
use crate::raster::outline::{Drawn, OutlineScratch, OutlineSettings, draw, fill};
use crate::raster::png::tests::fonts::{be32, cff_font, square_charstring, tables};
use crate::raster::tests::{rasterise_alone, request};
use crate::test_support::{latin_bytes, latin_glyph, latin_num_glyphs, with_table, with_wght_axis};
use fonts::*;
use hostile::price;
use hostile::{DRAWING, Hostile, READING, dense_font, hostile_outlines};
use read_fonts::ps::cff::charset::{CharsetKind, CustomCharset};

/// The size the hostile glyphs are drawn at.
const PX: f32 = 32.0;

/// The weight they are drawn at: between two peaks of the fonts that vary, so scalars are
/// worked out in full.
const WEIGHT: u16 = 800;

/// What "O" of `font` gives at [`PX`], drawn on its own.
fn draw_o(font: &Font) -> Raster {
    let request = RasterRequestAt { px: PX }.of(latin_glyph('O'));
    rasterise_alone(font, &request).expect("the font is not retired")
}

/// The units reading "O" of `font` takes at [`WEIGHT`], within `most`, and what that gave.
fn reading_within(font: &Font, most: u64) -> (u64, Read) {
    let (taken, _, read) = counted_within(font, most);
    (taken, read)
}

/// The same, with the units counted as spent between the two.
fn counted_within(font: &Font, most: u64) -> (u64, u64, Read) {
    let mut scratch = OutlineScratch::default();
    let answer = std::cell::Cell::new((0, 0, Read::Absent));
    font.call_at(WEIGHT, |model| {
        let work = Work::new(most);
        let read = OutlineReader::new(model).draw(
            GlyphId::new(u32::from(latin_glyph('O'))),
            Some(PX),
            |size| scratch.memory(size),
            &work,
            &mut ControlBoundsSink::new(),
        );
        answer.set((most - work.left(), work.spent(), read));
    });
    answer.get()
}

/// The units reading "O" of `font` takes, whatever a budget allows.
fn reading(font: &Font) -> u64 {
    reading_within(font, u64::MAX).0
}

fn opened(bytes: Vec<u8>) -> Font {
    Font::from_bytes(bytes, 0).expect("the font loads")
}

struct RasterRequestAt {
    px: f32,
}

impl RasterRequestAt {
    fn of(&self, glyph: u16) -> crate::raster::RasterRequest {
        crate::raster::RasterRequest {
            weight: WEIGHT,
            ..request(glyph, self.px, ColorFormat::Mono, 2_048)
        }
    }
}

/// The budget of a grey glyph at `px`.
fn budget(px: f32) -> u64 {
    Work::of_glyph(px).left()
}

/// The count is held to numbers worked out by hand from how each font is built, which no code of
/// the count takes part in.
#[test]
fn reading_costs_what_is_counted_by_hand() {
    for Hostile {
        what, font, units, ..
    } in hostile_outlines()
    {
        for n in [1, 2, 5] {
            let counted = reading(&opened(font(n)));
            assert_eq!(counted, units(n as u64), "{what}, {n} times");
        }
    }
}

/// A glyph is drawn as long as the work counted by hand is within the budget, and is blank one
/// step later; the font's other glyphs draw either way.
#[test]
fn a_glyph_is_drawn_up_to_its_budget() {
    assert_eq!(GLYPH_READ_WORK, READING);
    for hostile in hostile_outlines() {
        let most = hostile.most();
        let Hostile { what, font, .. } = hostile;
        assert!((1..65_000).contains(&most), "{what}: {most} times");
        for (n, fits) in [(most, true), (most + 1, false)] {
            let font = opened(font(n));
            let refused = matches!(draw_o(&font), Raster::Refused);
            assert_eq!(refused, !fits, "{what}, {n} times");
            let other = rasterise_alone(&font, &RasterRequestAt { px: PX }.of(latin_glyph('H')));
            assert!(matches!(other, Some(Raster::Grey(_))), "{what}");
            assert!(!font.is_retired(), "{what}");
        }
    }
}

/// A square of `side` units, as a `glyf` glyph.
fn glyf_square(side: i16) -> Vec<u8> {
    let mut g = Vec::new();
    for v in [1, 0, 0, side, side] {
        g.extend(v.to_be_bytes());
    }
    // The last point of the contour, no instructions, four points on the curve.
    g.extend([0, 3, 0, 0, 1, 1, 1, 1]);
    for v in [0, 0, side, 0, 0, side, 0, -side] {
        g.extend(v.to_be_bytes());
    }
    g
}

#[test]
fn a_refused_glyph_is_not_tried_again() {
    // Its lines cost too much; its box does: 32 ems a side, 2,016 px of an atlas of 2,048.
    let refused = [
        (dense_font(30_000), PX),
        (glyf(&glyf_square(32_000), &[]), 63.0),
    ];
    for (font, px) in refused {
        let font = Font::from_bytes(font, 0).expect("the font loads");
        let mut painter = crate::TextPainter::new(font);
        let mut scene = framebind_render::scene::Scene::default();
        let mut draw = |text: &str, x: f32| {
            painter.atlas_mut().begin_frame();
            let ink = framebind_render::color::Rgba(0, 0, 0, 255);
            painter.draw(&mut scene, text, (x, 40.0), px, ink);
            painter.rasterised()
        };
        // "H" is in the atlas beside it, so the box would find no room.
        let first = draw("HO", 0.0);
        // Nor at any other place in a pixel, over more frames than any retry waits.
        for frame in 0..200 {
            let x = (frame % 5) as f32 * 0.25;
            assert_eq!(draw("O", x), first, "frame {frame} at {px} px");
        }
    }
}

/// A box within the limit that takes nearly the whole atlas finds no room beside a glyph in use:
/// it is tried again once in 60 frames, not every second one.
#[test]
fn a_large_box_is_seldom_tried_again() {
    let font = Font::from_bytes(glyf(&glyf_square(15_000), &[]), 0).expect("the font loads");
    let mut painter = crate::TextPainter::new(font);
    let mut scene = framebind_render::scene::Scene::default();
    let mut tries = Vec::new();
    for _ in 0..60 {
        painter.atlas_mut().begin_frame();
        let ink = framebind_render::color::Rgba(0, 0, 0, 255);
        painter.draw(&mut scene, "HO", (0.0, 40.0), 136.0, ink);
        tries.push(painter.rasterised());
    }
    assert!(tries.iter().all(|n| *n == 2), "one try each: {tries:?}");
}

#[test]
fn work_is_spent_before_it_is_done() {
    let work = Work::new(10);
    assert!(work.spend(4) && work.spend(6));
    assert!(!work.is_over(), "all of it may be spent");
    assert!(work.spend(0) && !work.spend(1));
    assert!(work.is_over() && !work.spend(0), "over once, over for good");
    let work = Work::new(10);
    assert!(!work.spend(11));
    assert_eq!(work.left(), 10, "a refused step takes nothing");
    // The budget grows with the size up to a millisecond's work, and again for large glyphs.
    assert_eq!(budget(0.0), 650_000);
    assert_eq!(budget(32.0), DRAWING);
    assert_eq!(budget(111.0), 949_700);
    assert_eq!([112.0, 558.0].map(budget), [950_000; 2]);
    assert_eq!(budget(559.0), 950_300);
    assert_eq!(budget(2_000.0), 3_400_000);
    assert_eq!(budget(f32::INFINITY), budget(65_535.0));
    let color = |px| {
        let work = ColorWork::of_glyph(px);
        (work.outlines.left(), work.passes.left())
    };
    let at_2 = (
        COLOR_OUTLINE_WORK + 2 * COLOR_OUTLINE_PX_WORK,
        COLOR_PASS_WORK + 4 * COLOR_PASS_PX_WORK,
    );
    assert_eq!(color(2.0), at_2);
    assert!(color(1_023.0).1 < MAX_COLOR_PASS_WORK);
    assert_eq!(color(2_000.0).1, MAX_COLOR_PASS_WORK);
}

/// A box that reaches far past the em costs its pixels, whatever its edges.
#[test]
fn a_box_of_too_many_ems_is_refused() {
    let side = |ems: f32| {
        let g = glyf_square((ems * 1000.0) as i16);
        let font = Font::from_bytes(glyf(&g, &[]), 0).expect("the font loads");
        draw_o(&font)
    };
    let most = MAX_GLYPH_SQUARE_EMS.sqrt();
    assert!(matches!(side(most - 0.01), Raster::Grey(b) if b.w > 0));
    assert!(matches!(side(most + 0.01), Raster::Refused));
}

/// A font with a `VARC` table draws a glyph the table composes from the glyph's own outline.
#[test]
fn varc_composites_are_not_drawn() {
    let (o, i) = (latin_glyph('O'), latin_glyph('I'));
    // Version 1.0, the coverage at 24, no variations, conditions or axes, the composites at 30.
    let mut varc = vec![0, 1, 0, 0];
    for at in [24u32, 0, 0, 0, 30] {
        varc.extend(at.to_be_bytes());
    }
    // A coverage of "O" alone, then an INDEX of one composite: "I" as it is.
    varc.extend([0, 1, 0, 1]);
    varc.extend(o.to_be_bytes());
    let component = [vec![0], i.to_be_bytes().to_vec()].concat();
    varc.extend(crate::font::tests::cff2_index(&[component]));
    let font = Font::from_bytes(with_table(&latin_bytes(), b"VARC", &varc), 0).expect("it loads");
    let source = font.call(|model| {
        let glyph = model.outline_glyphs().get(GlyphId::new(u32::from(o)));
        glyph.is_some_and(|g| matches!(g, OutlineGlyph::Varc(_)))
    });
    assert_eq!(source, Some(true), "read-fonts composes it");
    let pixels = |font: &Font| match draw_o(font) {
        Raster::Grey(b) => (b.w, b.h, b.data),
        _ => panic!("O draws"),
    };
    assert_eq!(pixels(&font), pixels(&crate::test_support::latin_font()));
}

/// A `CFF2` or `CFF` font whose one Private DICT is `private`.
fn with_private_dict(font: &[u8], private: &[u8]) -> Vec<u8> {
    let (tag, mut table) = tables(font)
        .into_iter()
        .find(|t| t.0.starts_with(b"CFF"))
        .expect("a CFF table");
    // The operator that names the DICT follows its size and its offset, five bytes each.
    let named = (10..table.len())
        .find(|&at| {
            table[at] == 18
                && table[at - 10] == 29
                && table[at - 5] == 29
                && be32(&table, at - 9) == 0
        })
        .expect("an empty Private DICT");
    let at = table.len() as u32;
    table[named - 9..named - 5].copy_from_slice(&(private.len() as u32).to_be_bytes());
    table[named - 4..named].copy_from_slice(&at.to_be_bytes());
    table.extend(private);
    with_table(font, &tag, &table)
}

#[test]
fn a_font_of_costly_dicts_is_refused() {
    use crate::TextError;
    let opens = |font: Vec<u8>| match Font::from_bytes(font, 0) {
        Ok(_) => true,
        Err(TextError::BadFont) => false,
        Err(e) => panic!("{e}"),
    };
    // `defaultWidthX`, three bytes at a time: a DICT of `n` bytes, at 12 units each. A DICT may
    // take 20,000.
    let entries = |n: usize| {
        assert_eq!(n % 3, 0);
        [139, 139, 20].repeat(n / 3)
    };
    let glyph = vec![(latin_glyph('O'), square_charstring())];
    let private = |n| with_private_dict(&cff_font(&glyph), &entries(n));
    assert!(opens(private(1_665)));
    assert!(!opens(private(1_668)));
    // The top DICT, which has 23 bytes of its own.
    let top = |n| cff_with(&square_charstring(), &names_in_order(), &entries(n));
    assert!(opens(top(1_641)));
    assert!(!opens(top(1_644)));
    // 2,000,000 for all of a font, whose Font DICTs name one Private DICT, each a 90th of it.
    let many = |dicts| {
        let mut font = Cff2::new(square(), &SMALL_STORE);
        (font.private, font.font_dicts) = (entries(1_650), dicts);
        opens(font.font())
    };
    assert!(many(99));
    assert!(!many(101));
    // With a store of 64 regions a `blend` in it costs far more than its two bytes.
    let blends = |n: usize| {
        let store = Store {
            axes: 1,
            regions: 64,
            subtables: &[64],
        };
        let mut font = Cff2::new(square(), &store);
        font.private = [139, 23].repeat(n);
        font.font()
    };
    assert!(opens(blends(10)));
    assert!(!opens(blends(1_000)));
}

/// What is paid once for a glyph, whatever it draws: the difference between two fonts that differ
/// in that alone.
#[test]
fn what_a_glyph_pays_once_is_counted_by_hand() {
    let square = |store: &Store| Cff2::new(square(), store);
    let plain = reading(&opened(square(&SMALL_STORE).font()));
    // read-fonts keeps 8 Private DICTs and reads the ninth again for each glyph, with its Font
    // DICT, and starts each on the store's first subtable, one region on one axis here.
    let with_dicts = |dicts| {
        let mut font = square(&SMALL_STORE);
        font.font_dicts = dicts;
        reading(&opened(font.font()))
    };
    assert_eq!(with_dicts(8), plain);
    assert_eq!(with_dicts(9), plain + 2 * 20_000);
    // The scalars a charstring starts with: 16 regions of 64 axes at the most, 4 units each.
    let starts_on = |regions, axes| {
        let store = Store {
            axes,
            regions,
            subtables: &[regions],
        };
        reading(&opened(with_axes(&square(&store).font(), axes))) + 4 - plain
    };
    assert_eq!(starts_on(3, 5), 3 * 5 * 4);
    assert_eq!(starts_on(64, 64), 16 * 64 * 4);
    // The peaks shared by the glyphs of a `gvar`: read-fonts works 128 out at the most.
    let outline = glyf(&zigzag(4, 1, 9, 4), &[]);
    let with_peaks = |peaks: usize| {
        let peaks = vec![0x4000; 7 * peaks];
        reading(&opened(with_gvar(&with_axes(&outline, 7), 7, &peaks, &[])))
    };
    assert_eq!(with_peaks(0), reading(&opened(outline.clone())));
    assert_eq!(with_peaks(3) - with_peaks(0), 3 * 7 * 4);
    assert_eq!(with_peaks(300) - with_peaks(0), 128 * 7 * 4);
}

/// A glyph whose DICTs read-fonts does not keep takes the most they may cost from its budget, and is
/// counted as what they do: read by read-fonts and once more to be counted, with the top DICT, at 12
/// units a byte.
#[test]
fn unkept_dicts_count_as_what_they_cost() {
    let counted = |dicts: usize, private: usize, top: usize| {
        let mut font = Cff2::new(square(), &SMALL_STORE);
        font.font_dicts = dicts;
        font.private = [139, 139, 20].repeat(private / 3);
        font.top = [139, 139, 20].repeat(top / 3);
        let (taken, spent, read) = counted_within(&opened(font.font()), u64::MAX);
        assert_eq!(read, Read::Drawn);
        (taken, spent)
    };
    let (taken, spent) = counted(8, 0, 0);
    assert_eq!(taken, spent, "read-fonts keeps eight");
    let (more, unkept) = counted(9, 0, 0);
    assert_eq!(more, taken + 40_000);
    assert!((spent + 1..spent + 2_000).contains(&unkept), "{unkept}");
    assert_eq!(counted(9, 1_500, 0), (more, unkept + 2 * 1_500 * 12));
    assert_eq!(counted(9, 0, 1_500), (more, unkept + 1_500 * 12));
}

/// A store of more data subtables than are looked at is taken to have the most regions one may.
#[test]
fn a_store_of_many_subtables_costs_the_most() {
    let blend = |subtables: &[u16]| {
        let store = Store {
            axes: 1,
            regions: 1,
            subtables,
        };
        let units = |step: &[u8]| reading(&opened(Cff2::new(repeated(step, 1), &store).font()));
        // A number, and `blend` in place of an operator that only empties the stack.
        units(&[139, 16]) - units(&[139, 2])
    };
    // A value for the one region; for each of 64, and the axis of the 48 that are not kept.
    assert_eq!(blend(&[1; 64]), 4);
    assert_eq!(blend(&[1; 65]), (64 + 48) * 4);
}

/// A charset's ranges go on to the end of the font: the search for an accented character's parts
/// ends with the ones that can name a glyph, and is paid for by those.
#[test]
fn a_charset_is_searched_as_far_as_it_names_glyphs() {
    let glyphs = u32::from(latin_num_glyphs());
    // Ranges of one glyph each, none of them "H" or "I".
    let of_ranges = |format: u8, range: &[u8], count: usize| {
        let charset = [vec![format], range.repeat(count)].concat();
        opened(cff_with(&accented(b'H', b'I'), &charset, &[]))
    };
    let named = opened(cff_with(&accented(b'H', b'I'), &names_in_order(), &[]));
    for (format, range) in [(1, &[0xFF, 0xF0, 0][..]), (2, &[0xFF, 0xF0, 0, 0])] {
        let font = of_ranges(format, range, 100_000);
        let ranges = font.call(|model| {
            let glyphs = model.outline_glyphs_with(GlyphSourceOrder::BASE_OUTLINES);
            let charset = charstring::charset(glyphs.cff_font()?)?;
            Some(match charset.kind() {
                CharsetKind::Custom(CustomCharset::Format1(table)) => table.ranges().len(),
                CharsetKind::Custom(CustomCharset::Format2(table)) => table.ranges().len(),
                _ => panic!("a charset of ranges"),
            } as u16)
        });
        assert_eq!(ranges, Some(Some(glyphs as u16)), "format {format}");
        // Its parts are not found, so they are not paid for: 6 bytes of `H` and `I` in all.
        let parts = 2 * (price::BYTE + price::CALL);
        assert_eq!(reading(&font), reading(&named) - parts);
        assert_eq!(reading_within(&font, u64::MAX).1, Read::Absent);
    }
    assert_eq!(reading_within(&named, u64::MAX).1, Read::Drawn);
}

/// Synthetic bold moves each point of an outline, before the fill: 10 units each.
#[test]
fn emboldening_is_paid_for() {
    let mut scratch = OutlineScratch::default();
    let mut left = |embolden_px: f32, units: u64| {
        let mut pen = scratch.pen();
        pen.move_to(0.0, 0.0);
        for _ in 0..999 {
            pen.line_to(0.0, 0.0);
        }
        let settings = OutlineSettings {
            px: PX,
            offset_px: 0.0,
            embolden_px,
            max_side_px: 2_048,
        };
        let work = Work::new(units);
        let drawn = fill(&mut scratch, settings, &work);
        (matches!(drawn, Drawn::Refused), work.left())
    };
    let plenty = 1_000_000;
    let (_, plain) = left(0.0, plenty);
    // A point on another is not moved, so what is filled is the same.
    assert_eq!(left(0.5, plenty), (false, plain - 10_000));
    assert_eq!(left(0.5, 9_999), (true, 9_999));
}

/// The size check of a colour font reads the outline within a budget of its own.
#[test]
fn the_size_check_reads_within_a_budget() {
    // 3,000 px tall at 100 px, with as many points as cost 360,000 units and 375,000.
    for (points, is_read) in [(24_000, true), (25_000, false)] {
        let font = opened(glyf(&zigzag(points, 0, 30_000, points), &[]));
        let mut scratch = OutlineScratch::default();
        let o = latin_glyph('O');
        let too_big = font.call(|model| {
            crate::layout::too_big_for_grey(model, o, 100.0, 0.0, 2_048, &mut scratch)
        });
        assert_eq!(too_big, Some(is_read), "{points} points");
    }
}

/// read-fonts takes the last store a top DICT names whose place it can read, and reads a table
/// as its first byte says, whatever its tag: that store and that table are the ones checked.
#[test]
fn a_font_is_judged_by_the_store_in_use() {
    let small = || (SMALL_STORE.bytes(), false);
    let store = |axes, named| {
        let store = Store {
            axes,
            regions: 65,
            subtables: &[named],
        };
        (store.bytes(), false)
    };
    let opens = |stores: Vec<(Vec<u8>, bool)>, tag: &[u8; 4]| {
        let font = Cff2 {
            stores,
            glyph: square(),
            // Read as a `CFF` table, these are four empty INDEXes.
            top: vec![0; 8],
            tag: Some(*tag),
            ..Cff2::default()
        };
        Font::from_bytes(font.font(), 0).is_ok()
    };
    for tag in [b"CFF2", b"CFF "] {
        assert!(
            opens(vec![small(), store(64, 64)], tag),
            "within the bounds"
        );
        for costly in [store(1, 65), store(65, 1)] {
            let real = (small().0, true);
            assert!(!opens(vec![costly.clone()], tag));
            assert!(!opens(vec![small(), costly.clone()], tag), "a second store");
            assert!(
                !opens(vec![real, costly.clone()], tag),
                "after one that is no place"
            );
            // One that is not in use costs nothing.
            assert!(opens(vec![costly, small()], tag));
        }
    }
}

/// The first glyph at a weight waits until the font is placed on its axes: a font for which that
/// takes more than 1,000,000 units is refused.
#[test]
fn a_font_is_placed_on_its_axes_within_a_bound() {
    let opens = |axes: u16, avar: Option<Vec<u8>>| {
        let mut font = with_axes(&with_wght_axis(100, 400, 900), axes);
        if let Some(avar) = avar {
            font = replaced(&font, b"avar", avar);
        }
        let font = Font::from_bytes(font, 0).ok();
        // Each axis is moved to 0.8 of its way, and a store moves it on.
        let moved = font.as_ref().and_then(|font| {
            font.call_at(WEIGHT, |model| {
                let coords = model.normalized_coords().iter();
                coords.filter(|c| c.to_f32() > 0.79).count() as u16
            })
        });
        assert_eq!(moved, font.is_some().then_some(axes));
        font.is_some()
    };
    // 32 units an axis.
    assert!(opens(31_250, None));
    assert!(!opens(31_251, None));
    // One for 2 bytes of the table: 10 bytes and 4 a record.
    let mapped = |records| opens(31_000, Some(avar_table(31_000, records, None)));
    // 8,000 are left, and the maps of the other axes take 62,000 bytes already.
    assert!(!mapped(2));
    let mapped = |records| opens(1, Some(avar_table(1, records, None)));
    assert!(mapped(65_535));
    // 4 units for each axis of each region of each axis's row.
    let moved_by = |axes: u16, regions: u16| {
        let store = Store {
            axes,
            regions,
            subtables: &[regions],
        };
        opens(axes, Some(avar_table(axes, 3, Some(store.with_rows(axes)))))
    };
    assert!(moved_by(50, 98), "980,000 units and 7,000 for the bytes");
    assert!(!moved_by(50, 101), "1,010,000 units");
}

/// The fill is taken from what reading the outline left of the budget: a glyph that fits when
/// either is counted alone does not fit when both are.
#[test]
fn reading_and_filling_share_a_budget() {
    let font = opened(dense_font(3_700));
    let settings = OutlineSettings {
        px: PX,
        offset_px: 0.0,
        embolden_px: 0.0,
        max_side_px: 2_048,
    };
    let mut scratch = OutlineScratch::default();
    let o = latin_glyph('O');
    let alone_and_together = font.call(|model| {
        let mut memory = OutlineScratch::default();
        let mut pen = scratch.pen();
        let read = OutlineReader::new(model).draw(
            GlyphId::new(u32::from(o)),
            Some(PX),
            |size| memory.memory(size),
            &Work::of_reading(),
            &mut pen,
        );
        let filled = fill(&mut scratch, settings, &Work::of_glyph(PX));
        (
            read == Read::Drawn && matches!(filled, Drawn::Coverage(_)),
            matches!(draw(model, o, settings, &mut scratch), Drawn::Refused),
        )
    });
    assert_eq!(alone_and_together, Some((true, true)));
}
