//! Fonts whose "O" does one costly step many times, one for each step a font can ask of the
//! rasteriser, and the builders of their tables. `font/fuzz_seeds.rs` makes seeds of them.

use crate::font::tests::{cff2_index, cs_operand};
use crate::raster::png::tests::fonts::{
    be16, cff_font, cff_index, cs_number, font_of, square_charstring, tables,
};
use crate::raster::tests::with_glyphs;
use crate::test_support::{latin_glyph, latin_num_glyphs, with_wght_axis};

/// 0.5 and 1 as an F2Dot14.
const HALF: i16 = 0x2000;
const ONE: i16 = 0x4000;

/// Zeros for 64 deltas, in one byte.
pub(super) const ZEROS: u8 = 0xBF;

/// `font` with `table` as its one table of `tag`.
pub(super) fn replaced(font: &[u8], tag: &[u8; 4], table: Vec<u8>) -> Vec<u8> {
    let mut tables = tables(font);
    tables.retain(|t| &t.0 != tag);
    tables.push((*tag, table));
    let mut out = font_of(tables);
    out[..4].copy_from_slice(&font[..4]);
    out
}

/// `font`, a variable one, with `axes` axes that are all `wght`: a weight moves each of them.
pub(super) fn with_axes(font: &[u8], axes: u16) -> Vec<u8> {
    let mut fvar = Vec::new();
    // No instances: their size, which a font of many axes has no room for, is not read.
    for v in [
        1u16,
        0,
        16,
        2,
        axes,
        20,
        0,
        axes.wrapping_mul(4).wrapping_add(4),
    ] {
        fvar.extend(v.to_be_bytes());
    }
    for _ in 0..axes {
        fvar.extend(b"wght");
        for v in [100i32, 400, 900] {
            fvar.extend((v << 16).to_be_bytes());
        }
        fvar.extend([0, 0, 1, 0]);
    }
    replaced(font, b"fvar", fvar)
}

/// An `avar` of `axes` axes, the first with a map of `records` places and the others with none,
/// and in a version 2 table the store that moves each axis by the others.
pub(super) fn avar_table(axes: u16, records: u16, store: Option<Vec<u8>>) -> Vec<u8> {
    let version = if store.is_some() { 2 } else { 1 };
    let mut t = vec![0, version, 0, 0, 0, 0];
    t.extend(axes.to_be_bytes());
    t.extend(records.to_be_bytes());
    for record in 0..records {
        let place = match record {
            0 => -ONE,
            _ if record + 1 == records => ONE,
            _ => 1,
        };
        t.extend([place, place].iter().flat_map(|v| v.to_be_bytes()));
    }
    t.extend(vec![0; 2 * (usize::from(axes) - 1)]);
    if let Some(store) = store {
        // No map of the axes to rows, then the store's place.
        let at = t.len() as u32 + 8;
        t.extend(0u32.to_be_bytes());
        t.extend(at.to_be_bytes());
        t.extend(store);
    }
    t
}

/// The variable Latin fixture with "O" as `outline` and "I" as `part`.
pub(super) fn glyf(outline: &[u8], part: &[u8]) -> Vec<u8> {
    let glyphs = [(latin_glyph('I'), part), (latin_glyph('O'), outline)];
    with_glyphs(&with_wght_axis(100, 400, 900), &glyphs)
}

/// A simple glyph of `n` points that go up and down between y 0 and `height`, each `dx` further
/// right, in contours of `contour` points, all of them with the flags `flags`.
pub(super) fn zigzag_of(n: usize, dx: i16, height: i16, contour: usize, flags: u8) -> Vec<u8> {
    let contours = n.div_ceil(contour);
    let ends = (1..=contours).map(|c| ((c * contour).min(n) - 1) as u16);
    simple(ends, n, flags, dx, |i| {
        if i % 2 == 0 { height } else { -height }
    })
}

/// [`zigzag_of`] of points on the curve.
pub(crate) fn zigzag(n: usize, dx: i16, height: i16, contour: usize) -> Vec<u8> {
    zigzag_of(n, dx, height, contour, 1)
}

/// A simple glyph whose contours end at `ends`, with `n` points stored, each `dx` right of the
/// one before and `dy` of its index above it.
pub(super) fn simple(
    ends: impl Iterator<Item = u16>,
    n: usize,
    flags: u8,
    dx: i16,
    dy: impl Fn(usize) -> i16,
) -> Vec<u8> {
    let ends: Vec<u8> = ends.flat_map(u16::to_be_bytes).collect();
    let mut g = Vec::new();
    for v in [(ends.len() / 2) as i16, 0, 0, 1000, 1000] {
        g.extend(v.to_be_bytes());
    }
    g.extend(ends);
    g.extend(0u16.to_be_bytes());
    g.extend(vec![flags; n]);
    g.extend((0..n).flat_map(|_| dx.to_be_bytes()));
    g.extend((0..n).flat_map(|i| dy(i).to_be_bytes()));
    g
}

/// A composite glyph of `count` parts, each `glyph` turned a little and moved by (1, 1): every
/// point of it is multiplied and moved.
pub(super) fn turned_parts(glyph: u16, count: usize) -> Vec<u8> {
    const ARGS_ARE_XY_VALUES: u16 = 0x0002;
    const MORE_COMPONENTS: u16 = 0x0020;
    const TWO_BY_TWO: u16 = 0x0080;
    const SCALED_OFFSET: u16 = 0x0800;
    let mut g = Vec::new();
    for v in [-1i16, 0, 0, 0, 0] {
        g.extend(v.to_be_bytes());
    }
    for k in 0..count {
        let more = if k + 1 < count { MORE_COMPONENTS } else { 0 };
        let flags = ARGS_ARE_XY_VALUES | TWO_BY_TWO | SCALED_OFFSET | more;
        g.extend(flags.to_be_bytes());
        g.extend(glyph.to_be_bytes());
        g.extend([1, 1]);
        for v in [ONE - 7, 5, -5, ONE - 7] {
            g.extend(v.to_be_bytes());
        }
    }
    g
}

/// One tuple of a glyph's variation data: its index with its flags, the coordinates it states
/// (its peak, then the start and the end of its range, as the flags say) and its data.
#[derive(Clone)]
pub(super) struct Tuple {
    pub index: u16,
    pub coords: Vec<i16>,
    pub data: Vec<u8>,
}

/// The flags of a tuple's index.
pub(super) const PEAK: u16 = 0x8000;
pub(super) const RANGE: u16 = 0x4000;
pub(super) const OWN_POINTS: u16 = 0x2000;

impl Tuple {
    /// A tuple of one axis that applies between the default and the heaviest weight.
    pub(super) fn of(flags: u16, data: Vec<u8>) -> Tuple {
        Tuple {
            index: PEAK | flags,
            coords: vec![ONE],
            data,
        }
    }
}

/// The variation data of a glyph: `n` times `tuple`, with the packed point numbers `shared` for
/// all of them where there are some.
pub(super) fn variations(shared: Option<&[u8]>, tuple: &Tuple, n: usize) -> Vec<u8> {
    let flag = if shared.is_some() { 0x8000 } else { 0 };
    let headers = n * (4 + 2 * tuple.coords.len());
    let mut data = Vec::new();
    data.extend((n as u16 | flag).to_be_bytes());
    // Where there is no data its place does not matter, and the headers can be longer than the
    // place can say.
    let at = if tuple.data.is_empty() && shared.is_none() {
        4
    } else {
        u16::try_from(4 + headers).expect("the headers end within a u16")
    };
    data.extend(at.to_be_bytes());
    for _ in 0..n {
        data.extend((tuple.data.len() as u16).to_be_bytes());
        data.extend(tuple.index.to_be_bytes());
        data.extend(tuple.coords.iter().flat_map(|c| c.to_be_bytes()));
    }
    data.extend(shared.unwrap_or_default());
    data.extend(tuple.data.repeat(n));
    data
}

/// `font` with a `gvar` of `axes` axes that holds the variation data of `glyphs`, and `shared`,
/// the peaks its tuples can name by index.
pub(super) fn with_gvar(
    font: &[u8],
    axes: u16,
    shared: &[i16],
    glyphs: &[(u16, Vec<u8>)],
) -> Vec<u8> {
    let count = latin_num_glyphs();
    let shared_at = 20 + 4 * (u32::from(count) + 1);
    let data_at = shared_at + 2 * shared.len() as u32;
    // Version 1.0, long offsets.
    let mut t = vec![0, 1, 0, 0];
    t.extend(axes.to_be_bytes());
    t.extend(((shared.len() / usize::from(axes)) as u16).to_be_bytes());
    t.extend(shared_at.to_be_bytes());
    t.extend(count.to_be_bytes());
    t.extend(1u16.to_be_bytes());
    t.extend(data_at.to_be_bytes());
    let mut data: Vec<u8> = Vec::new();
    for g in 0..=count {
        t.extend((data.len() as u32).to_be_bytes());
        if let Some((_, own)) = glyphs.iter().find(|(glyph, _)| *glyph == g) {
            data.extend(own);
        }
    }
    t.extend(shared.iter().flat_map(|c| c.to_be_bytes()));
    t.extend(data);
    replaced(font, b"gvar", t)
}

/// `font` with `n` times `tuple` as the variation data of "O".
pub(super) fn varied(font: &[u8], shared: Option<&[u8]>, tuple: &Tuple, n: usize) -> Vec<u8> {
    let own = variations(shared, tuple, n);
    with_gvar(font, 1, &[], &[(latin_glyph('O'), own)])
}

/// The packed point numbers `numbers`, which ascend, in runs of `run` numbers of two bytes.
pub(super) fn packed_points(numbers: &[u16], run: usize) -> Vec<u8> {
    let mut out = (numbers.len() as u16 | 0x8000).to_be_bytes().to_vec();
    let mut last = 0;
    for run in numbers.chunks(run) {
        out.push(0x80 | (run.len() as u8 - 1));
        for n in run {
            out.extend((n - last).to_be_bytes());
            last = *n;
        }
    }
    out
}

/// The regions of an item variation store and the data subtables that name them.
pub(super) struct Store<'a> {
    pub axes: u16,
    pub regions: u16,
    /// The regions each subtable names, one after another from region 0 and around.
    pub subtables: &'a [u16],
}

impl Store<'_> {
    /// The store's bytes; each region rises from the default to its peak at half the axis and
    /// falls to 0 at its end.
    pub(super) fn bytes(&self) -> Vec<u8> {
        self.with_rows(0)
    }

    /// The store whose subtables have `rows` rows, a byte of 1 for each region.
    pub(super) fn with_rows(&self, rows: u16) -> Vec<u8> {
        let count = self.subtables.len() as u32;
        let regions_at = 8 + 4 * count;
        let mut t = vec![0, 1];
        t.extend(regions_at.to_be_bytes());
        t.extend((count as u16).to_be_bytes());
        let mut at = regions_at + 4 + 6 * u32::from(self.regions) * u32::from(self.axes);
        for named in self.subtables {
            t.extend(at.to_be_bytes());
            at += 6 + (2 + u32::from(rows)) * u32::from(*named);
        }
        t.extend(self.axes.to_be_bytes());
        t.extend(self.regions.to_be_bytes());
        for _ in 0..usize::from(self.regions) * usize::from(self.axes) {
            t.extend([0, HALF, ONE].iter().flat_map(|v| v.to_be_bytes()));
        }
        for named in self.subtables {
            t.extend([rows, 0, *named].iter().flat_map(|v| v.to_be_bytes()));
            t.extend((0..*named).flat_map(|i| (i % self.regions).to_be_bytes()));
            t.extend(vec![1; usize::from(rows) * usize::from(*named)]);
        }
        t
    }
}

/// A `CFF2` table and the font around it.
#[derive(Clone, Default)]
pub(super) struct Cff2 {
    /// The variation stores the top DICT names, in order, and whether it gives each place as a
    /// real number, which no reader takes for an offset.
    pub stores: Vec<(Vec<u8>, bool)>,
    /// The charstring of "O".
    pub glyph: Vec<u8>,
    /// Bytes before the first entry of the top DICT.
    pub top: Vec<u8>,
    pub subrs: Vec<Vec<u8>>,
    /// The Private DICT.
    pub private: Vec<u8>,
    /// The tag the table goes under.
    pub tag: Option<[u8; 4]>,
    /// How many Font DICTs there are; every glyph uses the last.
    pub font_dicts: usize,
}

impl Cff2 {
    /// A font with one store.
    pub(super) fn new(glyph: Vec<u8>, store: &Store<'_>) -> Cff2 {
        Cff2 {
            stores: vec![(store.bytes(), false)],
            glyph,
            ..Cff2::default()
        }
    }

    /// The variable Latin fixture with these outlines in place of its `glyf`.
    pub(super) fn font(&self) -> Vec<u8> {
        let mut tables = charstring_tables(&with_wght_axis(100, 400, 900));
        tables.push((self.tag.unwrap_or(*b"CFF2"), self.table()));
        let mut font = font_of(tables);
        font[..4].copy_from_slice(b"OTTO");
        font
    }

    fn table(&self) -> Vec<u8> {
        let int = |v: usize| [&[29][..], &(v as u32).to_be_bytes()].concat();
        // A real number as long as an integer: `at` in decimal, with spare zeros before it.
        let real = |v: usize| {
            let mut nibbles: Vec<u8> = format!("{v:07}").bytes().map(|b| b - b'0').collect();
            nibbles.push(0xF);
            let bytes = nibbles.chunks(2).map(|n| n[0] << 4 | n[1]);
            [30].into_iter().chain(bytes).collect::<Vec<u8>>()
        };
        let o = latin_glyph('O');
        let strings: Vec<Vec<u8>> = (0..latin_num_glyphs())
            .map(|g| {
                if g == o {
                    self.glyph.clone()
                } else {
                    Vec::new()
                }
            })
            .collect();
        let dict_len = self.top.len() + 6 * self.stores.len() + 6 + 7 + 7;
        let mut after = cff2_index(&self.subrs);
        let start = 5 + dict_len;
        let mut dict = self.top.clone();
        for (store, is_real) in &self.stores {
            let at = start + after.len();
            dict.extend(if *is_real { real(at) } else { int(at) });
            dict.push(24);
            // The length before a store is not read.
            after.extend([0, 0]);
            after.extend(store);
        }
        dict.extend(int(start + after.len()));
        dict.push(17);
        after.extend(cff2_index(&strings));
        let private_at = start + after.len();
        after.extend(&self.private);
        let font_dict = [int(self.private.len()), int(private_at), vec![18]].concat();
        let dicts = self.font_dicts.max(1);
        dict.extend(int(start + after.len()));
        dict.extend([12, 36]);
        after.extend(cff2_index(&vec![font_dict; dicts]));
        // Format 3: one range of every glyph, in the last Font DICT.
        dict.extend(int(start + after.len()));
        dict.extend([12, 37]);
        after.extend([3, 0, 1, 0, 0, dicts as u8 - 1, 0xFF, 0xFF]);
        assert_eq!(dict.len(), dict_len);
        let mut table = vec![2, 0, 5];
        table.extend((dict.len() as u16).to_be_bytes());
        [table, dict, after].concat()
    }
}

/// The tables of `font` but for its outlines, with the `maxp` of a font of charstrings.
fn charstring_tables(font: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    let mut tables = tables(font);
    tables.retain(|t| &t.0 != b"glyf" && &t.0 != b"loca");
    let maxp = tables.iter_mut().find(|t| &t.0 == b"maxp").expect("maxp");
    let glyphs = be16(&maxp.1, 4) as u16;
    maxp.1 = [&[0, 0, 0x50, 0], &glyphs.to_be_bytes()[..]].concat();
    tables
}

/// The Latin fixture with `CFF ` outlines whose "O" is `glyph`, with `charset` as the charset and
/// `top` before the entries of the top DICT.
pub(super) fn cff_with(glyph: &[u8], charset: &[u8], top: &[u8]) -> Vec<u8> {
    let int = |v: usize| [&[29][..], &(v as u32).to_be_bytes()].concat();
    let o = latin_glyph('O');
    let strings: Vec<Vec<u8>> = (0..latin_num_glyphs())
        .map(|g| if g == o { glyph.to_vec() } else { vec![14] })
        .collect();
    let strings = cff_index(&strings);
    let dict_len = top.len() + 6 + 6 + 11;
    // The header, a Name INDEX of "F", the Top DICT INDEX, then no strings and no subroutines.
    let start = 4 + 6 + 11 + dict_len + 4;
    let charset_at = start + strings.len();
    let entries = [
        top.to_vec(),
        int(start),
        vec![17],
        int(charset_at),
        vec![15],
        int(0),
        int(start),
        vec![18],
    ];
    let dict = entries.concat();
    assert_eq!(dict.len(), dict_len);
    let names = [0, 1, 1, 1, 2, b'F'];
    let head = [
        &[1, 0, 4, 4][..],
        &names,
        &cff_index(&[dict]),
        &[0, 0, 0, 0],
    ]
    .concat();
    assert_eq!(head.len(), start);
    let cff = [&head[..], &strings, charset].concat();
    let mut tables = charstring_tables(&with_wght_axis(100, 400, 900));
    tables.push((*b"CFF ", cff));
    let mut font = font_of(tables);
    font[..4].copy_from_slice(b"OTTO");
    font
}

/// `dx dy rmoveto` and a square of 500 units, as a charstring with no `endchar`.
pub(super) fn square() -> Vec<u8> {
    let mut c = square_charstring();
    c.pop();
    c
}

/// A charstring that draws [`square`], pushes and drops 16 zeros, does `step` `n` times and drops
/// what that left. An operator with too few numbers takes the ones that were there before.
pub(super) fn repeated(step: &[u8], n: usize) -> Vec<u8> {
    // An operator no charstring has: it only empties the stack.
    const DROP_ALL: u8 = 2;
    let zeros = [vec![139; 16], vec![DROP_ALL]].concat();
    [square(), zeros, step.repeat(n), vec![DROP_ALL]].concat()
}

/// [`square`], then the glyphs of the standard encoding's `base` and `accent` over it.
pub(super) fn accented(base: u8, accent: u8) -> Vec<u8> {
    let codes = [base, accent].map(|code| cs_number(i32::from(code)));
    [square(), vec![139, 139], codes.concat(), vec![14]].concat()
}

/// A charset by which glyph `n` has the `n`th standard name.
pub(super) fn names_in_order() -> Vec<u8> {
    [&[2, 0, 1][..], &latin_num_glyphs().to_be_bytes()].concat()
}

/// One region on one axis.
pub(super) const SMALL_STORE: Store = Store {
    axes: 1,
    regions: 1,
    subtables: &[1],
};

/// The font whose "O" does `step` `n` times after its square.
pub(super) fn steps(step: &[u8], n: usize) -> Vec<u8> {
    Cff2::new(repeated(step, n), &SMALL_STORE).font()
}

/// `n` lines of a `CFF` glyph across the em and back.
pub(super) fn dense_lines(n: usize) -> Vec<u8> {
    let mut c = [cs_number(0), cs_number(0), vec![21]].concat();
    for i in 0..n {
        let up = if i % 2 == 0 { 1000 } else { -1000 };
        c.extend([cs_number(i32::from(i % 8 == 0)), cs_number(up), vec![5]].concat());
    }
    cff_font(&[(latin_glyph('O'), c)])
}

/// `roll` of the whole stack: 511 numbers, then `n` rolls by 1.
pub(super) fn full_rolls(n: usize) -> Vec<u8> {
    let roll = [cs_operand(511), cs_operand(1), vec![12, 30]].concat();
    let glyph = [square(), vec![139; 511], roll.repeat(n), vec![2]].concat();
    Cff2::new(glyph, &SMALL_STORE).font()
}
