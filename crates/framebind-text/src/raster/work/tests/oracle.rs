//! The count held to what read-fonts says it reads: its evaluator's calls, its own readers of
//! packed lists, and the points it gives.

use std::cell::Cell;

use read_fonts::model::Error;
use read_fonts::model::glyph::outline::NullSink;
use read_fonts::model::glyph::outline::PathSink;
use read_fonts::ps::cff::index::Index;
use read_fonts::ps::charstring::{CharstringContext, CharstringKind, evaluate};
use read_fonts::tables::variations::{PackedDeltas, PackedPointNumbers};
use read_fonts::{FontData, TableProvider};

use super::fonts::{Cff2, SMALL_STORE, accented, cff_with, names_in_order, repeated};
use super::hostile::price;
use super::*;
use crate::raster::work::glyf::{delta_count, packed_points};

/// Random numbers, the same on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 8) % end
    }
}

/// read-fonts reads a list of packed point numbers and counts packed deltas as the count does,
/// on bytes that make sense and on bytes that do not.
#[test]
fn packed_lists_are_read_as_read_fonts_reads_them() {
    let mut random = Random(7);
    let (mut cut, mut long) = (0, 0);
    for round in 0..40_000 {
        let len = random.below(40) as usize;
        let mut bytes: Vec<u8> = (0..len).map(|_| random.below(256) as u8).collect();
        // Half of them start with a count that the bytes can hold.
        if round % 2 == 0 && len > 0 {
            bytes[0] = random.below(len as u64) as u8;
        }
        let (list, rest) = PackedPointNumbers::split_off_front(FontData::new(&bytes));
        let work = Work::new(u64::MAX);
        let ours = packed_points(&bytes, &work).expect("there is no end of units");
        assert_eq!(ours.count, u64::from(list.count()), "{bytes:?}");
        assert_eq!(
            bytes.len().saturating_sub(ours.bytes),
            rest.len(),
            "{bytes:?}"
        );
        // A list of no numbers names every point; read-fonts' iterator goes on for ever then.
        if ours.count > 0 {
            let numbers: Vec<u16> = list.iter().collect();
            let last = numbers.last().map_or(0, |n| u64::from(*n));
            assert!(ours.last >= last, "{bytes:?}: {} and {last}", ours.last);
            cut += usize::from((numbers.len() as u64) < ours.count && last > 0);
            long += usize::from(ours.last == last && last > 255);
        }
        let deltas = PackedDeltas::consume_all(FontData::new(&bytes)).count_or_compute();
        assert_eq!(delta_count(&bytes), deltas as u64, "{bytes:?}");
    }
    assert!(cut > 1_000, "{cut} lists were cut off");
    assert!(long > 1_000, "{long} lists came past 255");
}

/// read-fonts' own context, which notes what the evaluator asks it for.
struct Asked<'a> {
    parts: (&'a [u8], &'a Index<'a>, &'a Index<'a>, &'a Index<'a>),
    bytes: Cell<u64>,
    calls: Cell<u64>,
}

impl Asked<'_> {
    fn note<'p>(&self, program: &'p [u8]) -> &'p [u8] {
        self.bytes.set(self.bytes.get() + program.len() as u64);
        self.calls.set(self.calls.get() + 1);
        program
    }
}

impl CharstringContext for Asked<'_> {
    fn kind(&self) -> CharstringKind {
        self.parts.kind()
    }

    fn seac_components(&self, base: i32, accent: i32) -> Result<[&[u8]; 2], Error> {
        let parts = self.parts.seac_components(base, accent)?;
        Ok(parts.map(|part| self.note(part)))
    }

    fn global_subr(&self, index: i32) -> Result<&[u8], Error> {
        Ok(self.note(self.parts.global_subr(index)?))
    }

    fn subr(&self, index: i32) -> Result<&[u8], Error> {
        Ok(self.note(self.parts.subr(index)?))
    }
}

/// The bytes of charstrings read-fonts asks for to draw "O" of `font`, and how many charstrings
/// they are.
fn asked_for(font: &Font) -> (u64, u64) {
    let asked = Cell::new((0, 0));
    font.call_at(WEIGHT, |model| {
        let glyphs = model.outline_glyphs_with(GlyphSourceOrder::BASE_OUTLINES);
        let OutlineGlyph::Cff(glyph) = glyphs
            .get(GlyphId::new(u32::from(latin_glyph('O'))))
            .expect("O has an outline")
        else {
            panic!("a charstring");
        };
        let cff = glyph.cff_font();
        let context = Asked {
            parts: (
                cff.data(),
                cff.charstrings(),
                cff.global_subrs(),
                &Index::Empty,
            ),
            bytes: Cell::new(0),
            calls: Cell::new(0),
        };
        let program = cff.charstrings().get(usize::from(latin_glyph('O')));
        let program = context.note(program.expect("its charstring"));
        let mut sink = NullSink;
        evaluate(&context, None, program, &mut sink).expect("it draws");
        asked.set((context.bytes.get(), context.calls.get()));
    });
    asked.get()
}

/// Every byte of a charstring that read-fonts' evaluator asks for is counted, through nested
/// subroutines and the parts of an accented character, and nothing else is.
#[test]
fn every_byte_asked_for_is_counted() {
    const CALL: u8 = 29;
    const RETURN: u8 = 11;
    // Subroutine k calls the next one twice; the last draws two lines.
    let mut subrs: Vec<Vec<u8>> = (0..6)
        .map(|k| vec![33 + k, CALL, 33 + k, CALL, RETURN])
        .collect();
    subrs.push(vec![149, 149, 5, 140, 6, RETURN]);
    let mut nested = Cff2::new(repeated(&[32, CALL], 3), &SMALL_STORE);
    nested.subrs = subrs;
    let font = opened(nested.font());
    let (bytes, calls) = asked_for(&font);
    assert_eq!(calls, 1 + 3 * 127, "each call of the tree");
    let charstrings = bytes * price::BYTE + calls * price::CALL;
    assert_eq!(reading(&font), charstrings + price::REGION_AXIS);

    // "O" is "H" with "I" as its accent, by the codes of the standard encoding.
    let accented = opened(cff_with(&accented(b'H', b'I'), &names_in_order(), &[]));
    let (bytes, calls) = asked_for(&accented);
    assert_eq!(calls, 3);
    let looked_at = 2 * u64::from(latin_num_glyphs());
    let charstrings = bytes * price::BYTE + calls * price::CALL;
    assert_eq!(reading(&accented), charstrings + looked_at);
}

/// A sink that counts the points it is given.
#[derive(Default)]
struct Given(u64);

impl PathSink for Given {
    fn move_to(&mut self, _: f32, _: f32) {
        self.0 += 1;
    }
    fn line_to(&mut self, _: f32, _: f32) {
        self.0 += 1;
    }
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {
        self.0 += 2;
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        self.0 += 3;
    }
    fn close(&mut self) {}
}

/// The places of the points of "O" that read-fonts goes through for the variations of `font`, a
/// composite or an empty glyph: its iterator says how far it came.
fn places_passed(font: &Font) -> u64 {
    let passed = Cell::new(0);
    font.call_at(WEIGHT, |model| {
        let gvar = model.tables().selected_gvar().expect("a gvar");
        let o = GlyphId::new(u32::from(latin_glyph('O')));
        let data = gvar.glyph_variation_data(o).expect("it reads");
        for tuple in data.expect("O has variations").tuples() {
            let mut deltas = tuple.deltas();
            while deltas.next().is_some() {}
            passed.set(passed.get() + deltas.cur as u64);
        }
    });
    passed.get()
}

/// No step of read-fonts is free: each point it gives costs at least 5 units, which is less than
/// any path takes for one, and each place it passes at least one.
#[test]
fn every_point_given_and_every_place_passed_is_paid_for() {
    let mut passed = 0;
    for Hostile { what, font, .. } in hostile_outlines() {
        let font = opened(font(3));
        let work = Work::new(u64::MAX);
        let given = Cell::new(0);
        let mut scratch = OutlineScratch::default();
        font.call_at(WEIGHT, |model| {
            let mut sink = Given::default();
            OutlineReader::new(model).draw(
                GlyphId::new(u32::from(latin_glyph('O'))),
                Some(PX),
                |size| scratch.memory(size),
                &work,
                &mut sink,
            );
            given.set(sink.0);
        });
        let units = u64::MAX - work.left();
        assert!(units >= 5 * given.get(), "{what}: {} points", given.get());
        if what.contains("composite") || what.contains("empty glyph") {
            let places = places_passed(&font);
            assert!(units >= places, "{what}: {places} places for {units} units");
            passed += places;
        }
    }
    assert!(
        passed >= 4 * 3 * 65_535,
        "each font goes that far: {passed}"
    );
}
