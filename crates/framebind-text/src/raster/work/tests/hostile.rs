//! One font for each step a font can make a grey glyph do over and over, with what reading its
//! "O" costs, counted by hand from how the font is built. The prices are written out again here:
//! a cost that changes, and a step that is no longer counted, fail the tests of this list.

use super::fonts::*;
use crate::raster::tests::composite_of;
use crate::test_support::latin_glyph;

/// The prices, each beside what it is for in `charstring.rs` and `glyf.rs`.
pub(super) mod price {
    pub const BYTE: u64 = 12;
    pub const CALL: u64 = 20;
    pub const FLEX: u64 = 12;
    pub const ROLL: u64 = 1_000;
    pub const SQRT: u64 = 50;
    pub const REGION_AXIS: u64 = 4;
    pub const PART: u64 = 90;
    pub const POINT: u64 = 15;
    pub const CONTOUR: u64 = 12;
    pub const MOVED: u64 = 1;
    pub const TUPLE: u64 = 30;
    pub const TUPLE_AXIS: u64 = 4;
    pub const WORKED_OUT: u64 = 2;
    pub const NAMED: u64 = 9;
    pub const LISTED: u64 = 3;
    pub const PASSED: u64 = 1;
    pub const COUNTED_BYTE: u64 = 3;
    pub const COUNTED_POINT: u64 = 3;
}

/// The budget for reading a grey glyph, and the one for all of it at 32 px, written out again.
pub(super) const READING: u64 = 370_000;
pub(super) const DRAWING: u64 = 650_000 + 32 * 2_700;

/// One step, the font whose "O" does it `n` times, and the units that reading the outline takes.
pub(crate) struct Hostile {
    pub what: &'static str,
    pub font: Box<dyn Fn(usize) -> Vec<u8>>,
    pub units: Box<dyn Fn(u64) -> u64>,
    /// What filling the outline takes at 32 px, for a glyph that the budget for all of it stops.
    pub fill: Option<fn(u64) -> u64>,
}

impl Hostile {
    /// The most times the budgets of a grey glyph pay for.
    pub(crate) fn most(&self) -> usize {
        let fits = |n: u64| {
            let reading = (self.units)(n);
            reading <= READING && self.fill.is_none_or(|fill| reading + fill(n) <= DRAWING)
        };
        // As many as fit a font, give or take.
        let times: Vec<u64> = (1..=65_000).collect();
        times.partition_point(|n| fits(*n))
    }
}

fn hostile(
    what: &'static str,
    font: impl Fn(usize) -> Vec<u8> + 'static,
    units: impl Fn(u64) -> u64 + 'static,
) -> Hostile {
    Hostile {
        what,
        font: Box::new(font),
        units: Box::new(units),
        fill: None,
    }
}

/// A charstring of [`repeated`] over [`SMALL_STORE`]: 33 bytes beside the steps, started on a
/// subtable of one region and one axis.
fn charstring(bytes: u64) -> u64 {
    (33 + bytes) * price::BYTE + price::CALL + price::REGION_AXIS
}

/// `step`, which costs `apart` past its bytes, over and over.
fn operator(what: &'static str, step: &'static [u8], apart: u64) -> Hostile {
    let bytes = step.len() as u64;
    hostile(
        what,
        move |n| steps(step, n),
        move |n| charstring(n * bytes) + n * apart,
    )
}

/// Every way to make a charstring cost much to read.
fn charstrings() -> Vec<Hostile> {
    const HMOVETO: u8 = 22;
    // Two subtables, so that each `vsindex` names another than the one in use.
    const WIDE: Store = Store {
        axes: 64,
        regions: 16,
        subtables: &[16, 16],
    };
    const MANY: Store = Store {
        axes: 1,
        regions: 64,
        subtables: &[64],
    };
    let first = |axes: u64| 16 * axes * price::REGION_AXIS;
    vec![
        operator("bytes of a charstring", &[HMOVETO], 0),
        Hostile {
            // A square of 16 px, its two level sides a step each. Then two curves for each flex, each
            // a line that goes nowhere: 11 units a line, 18 a curve, 5 a step.
            fill: Some(|n| 4 * 11 + 5 * (1 + 16 + 1 + 16) + n * 2 * (18 + 11)),
            ..operator("flexes", &[12, 35], price::FLEX)
        },
        // The largest number, its square root, and an operator that only empties the stack.
        operator(
            "roots",
            &[255, 0x7F, 0xFF, 0xFF, 0xFF, 12, 26, 2],
            price::SQRT,
        ),
        hostile("rolls", full_rolls, |n| {
            // The square and the 511 numbers, then 8 bytes a roll and one at the end.
            (15 + 511 + 8 * n + 1) * price::BYTE
                + price::CALL
                + price::REGION_AXIS
                + n * price::ROLL
        }),
        hostile(
            "subroutines",
            |n| {
                // `callgsubr` of subroutine 0, which is a `return`.
                let mut font = Cff2::new(repeated(&[32, 29], n), &SMALL_STORE);
                font.subrs = vec![vec![11]];
                font.font()
            },
            |n| charstring(2 * n) + n * (price::BYTE + price::CALL),
        ),
        hostile(
            "blends",
            |n| Cff2::new(repeated(&[139, 16], n), &MANY).font(),
            move |n| {
                // Each walks 64 regions and works out the 48 that are not kept.
                let blend = (64 + 48) * price::REGION_AXIS;
                (33 + 2 * n) * price::BYTE + price::CALL + first(1) + n * blend
            },
        ),
        hostile(
            "subtables of the store",
            |n| {
                let steps = repeated(&[140, 15, 139, 15], n);
                with_axes(&Cff2::new(steps, &WIDE).font(), 64)
            },
            move |n| (33 + 4 * n) * price::BYTE + price::CALL + (1 + 2 * n) * first(64),
        ),
    ]
}

/// The points of the glyphs whose variations cost much.
const POINTS: usize = 1_020;

/// What a simple glyph of [`POINTS`] points in one contour costs without its variations, and what
/// each tuple costs that does not name them all, but for the ones it names.
const OUTLINE: u64 = price::PART + POINTS as u64 * price::POINT + price::CONTOUR;
const WORKED_OUT: u64 =
    price::TUPLE + price::TUPLE_AXIS + (POINTS as u64 + 4) * price::WORKED_OUT + 1;

/// Every way to make a `glyf` outline cost much, but for its variations.
fn outlines() -> Vec<Hostile> {
    let i = latin_glyph('I');
    vec![
        // Points a unit apart: they cost, and not their edges.
        hostile(
            "points",
            |n| glyf(&zigzag(n, 0, 1, n), &[]),
            |n| price::PART + n * price::POINT + price::CONTOUR,
        ),
        hostile(
            "contours",
            |n| glyf(&zigzag(2 * n, 1, 1, 2), &[]),
            |n| price::PART + n * (2 * price::POINT + price::CONTOUR),
        ),
        hostile(
            "parts",
            move |n| glyf(&turned_parts(i, n), &zigzag(60, 1, 1, 60)),
            |n| {
                let part = price::PART + 60 * (price::POINT + price::MOVED) + price::CONTOUR;
                price::PART + n * part
            },
        ),
        // read-fonts does not bound how many there are.
        hostile(
            "empty parts",
            move |n| glyf(&composite_of(i, n), &[]),
            |n| price::PART + n * price::PART,
        ),
    ]
}

/// Every way to make the variations of an outline cost much.
fn varied_outlines() -> Vec<Hostile> {
    let outline = || glyf(&zigzag(POINTS, 1, 9, POINTS), &[]);
    let two = packed_points(&[0, 600], 2);
    let half: Vec<u16> = (0..512).map(|n| 2 * n).collect();
    let half = packed_points(&half, 128);
    // The two points' deltas: a run of two bytes for x, and one for y.
    let moved = || Tuple::of(0, vec![1, 5, 6, 1, 7, 8]);
    let own = Tuple::of(OWN_POINTS, [&two[..], &[1, 5, 6, 1, 7, 8]].concat());
    vec![
        hostile(
            "tuples that name two points",
            move |n| varied(&outline(), Some(&two), &moved(), n),
            |n| OUTLINE + 2 * price::LISTED + n * (WORKED_OUT + 2 * price::NAMED),
        ),
        hostile(
            "tuples with two points of their own",
            move |n| varied(&outline(), None, &own, n),
            |n| OUTLINE + n * (WORKED_OUT + 2 * (price::LISTED + price::NAMED)),
        ),
        hostile(
            "tuples that name half the points",
            move |n| varied(&outline(), Some(&half), &Tuple::of(0, vec![ZEROS; 16]), n),
            |n| OUTLINE + 512 * price::LISTED + n * (WORKED_OUT + 512 * price::NAMED),
        ),
        hostile(
            "tuples that name no point",
            move |n| varied(&outline(), None, &Tuple::of(0, vec![5; 40]), n),
            |n| OUTLINE + n * WORKED_OUT,
        ),
        hostile(
            "tuples that move every point",
            // A list of no points names them all. Each delta is a run of its own.
            move |n| {
                varied(
                    &outline(),
                    Some(&[0]),
                    &Tuple::of(0, vec![0x80; 2 * (POINTS + 4)]),
                    n,
                )
            },
            |n| {
                let points = POINTS as u64 + 4;
                OUTLINE + n * (price::TUPLE + price::TUPLE_AXIS + points / 4 + 2 * points)
            },
        ),
        hostile(
            "tuples over contours that end at one point",
            |n| {
                let ends = simple((0..12_000).map(|_| 0), 1, 1, 0, |_| 0);
                let named = packed_points(&[0], 1);
                varied(
                    &glyf(&ends, &[]),
                    Some(&named),
                    &Tuple::of(0, vec![0, 0, 0, 0]),
                    n,
                )
            },
            |n| {
                let outline = price::PART + price::POINT + 12_000 * price::CONTOUR;
                let tuple = price::TUPLE
                    + price::TUPLE_AXIS
                    + 5 * price::WORKED_OUT
                    + 12_000
                    + price::NAMED;
                outline + price::LISTED + n * tuple
            },
        ),
        hostile(
            "axes of tuples",
            |n| {
                let coords = [vec![0x4000; 1_000], vec![0; 1_000], vec![0x4000; 1_000]].concat();
                let tuple = Tuple {
                    index: PEAK | RANGE,
                    coords,
                    data: Vec::new(),
                };
                let font = with_axes(&glyf(&zigzag(4, 1, 9, 4), &[]), 1_000);
                let own = variations(None, &tuple, n);
                with_gvar(&font, 1_000, &[], &[(latin_glyph('O'), own)])
            },
            |n| {
                let outline = price::PART + 4 * price::POINT + price::CONTOUR;
                let points = 8 * price::WORKED_OUT + 1;
                outline + n * (price::TUPLE + 1_000 * price::TUPLE_AXIS + points)
            },
        ),
    ]
}

/// Every way to make the variations of a glyph cost much that is no outline: a composite of one
/// part, and an empty glyph.
fn varied_places() -> Vec<Hostile> {
    /// The tuples of a composite or an empty glyph, and what one costs past its header.
    struct Places {
        what: [&'static str; 2],
        named: Option<Vec<u8>>,
        listed: u64,
        tuple: Tuple,
        units: u64,
    }
    let kinds = [
        Places {
            what: [
                "tuples of a composite that name point 65,535",
                "tuples of an empty glyph that name point 65,535",
            ],
            named: Some(packed_points(&[65_535], 1)),
            listed: 1,
            tuple: Tuple::of(0, vec![0, 0, 0, 0]),
            units: price::NAMED + 65_535 * price::PASSED,
        },
        Places {
            what: [
                "tuples of a composite with no list",
                "tuples of an empty glyph with no list",
            ],
            named: None,
            listed: 0,
            // 64 zeros a byte, for as many points as there are numbers.
            tuple: Tuple::of(0, vec![ZEROS; 2_048]),
            units: 2_048 * price::COUNTED_BYTE + 65_536 * price::COUNTED_POINT,
        },
    ];
    let mut all = Vec::new();
    for places in kinds {
        for (what, is_composite) in places.what.into_iter().zip([true, false]) {
            let (named, tuple) = (places.named.clone(), places.tuple.clone());
            let (listed, units) = (places.listed * price::LISTED, places.units);
            let part = if is_composite {
                price::PART + 4 * (price::POINT + price::MOVED) + price::CONTOUR
            } else {
                0
            };
            all.push(hostile(
                what,
                move |n| {
                    let o = if is_composite {
                        composite_of(latin_glyph('I'), 1)
                    } else {
                        Vec::new()
                    };
                    let font = glyf(&o, &zigzag(4, 1, 9, 4));
                    varied(&font, named.as_deref(), &tuple, n)
                },
                move |n| {
                    price::PART + part + listed + n * (price::TUPLE + price::TUPLE_AXIS + units)
                },
            ));
        }
    }
    all
}

/// Every way to make a grey glyph cost much to read.
pub(crate) fn hostile_outlines() -> Vec<Hostile> {
    let lists = [
        charstrings(),
        outlines(),
        varied_outlines(),
        varied_places(),
    ];
    lists.into_iter().flatten().collect()
}

/// `n` lines across the em and back: a glyph whose fill costs much.
pub(crate) fn dense_font(n: usize) -> Vec<u8> {
    dense_lines(n)
}
