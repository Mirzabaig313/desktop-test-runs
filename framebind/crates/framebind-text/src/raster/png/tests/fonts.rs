//! Strike tables for the tests: `CBLC` and `CBDT` with one strike of several glyphs, and `sbix`
//! with several strikes, each entry's bytes given whole, so a test can make a header lie; and a
//! single face's tables taken apart and put together again, a `name` table, and a Latin font
//! with `CFF ` outlines.

use crate::test_support::latin_bytes;

/// One glyph's bitmap in a `CBDT` strike: small metrics with the width and height as given (a
/// PNG's own are at bytes 16 to 23), then its data: for image format 17 the data's length and
/// the PNG, for format 1 the pixels.
pub(crate) struct CbdtGlyph<'a> {
    pub glyph: u16,
    pub data: &'a [u8],
    pub w: u8,
    pub h: u8,
    pub bearing_x: i8,
    pub bearing_y: i8,
}

impl<'a> CbdtGlyph<'a> {
    /// `png` for `glyph`, its metrics' size read from the PNG's header.
    pub(crate) fn of(glyph: u16, png: &'a [u8], bearing_x: i8, bearing_y: i8) -> Self {
        Self {
            glyph,
            data: png,
            w: png[19],
            h: png[23],
            bearing_x,
            bearing_y,
        }
    }
}

/// `CBLC` and `CBDT` (version 3.0) with one strike at `ppem` (both axes) and bit depth 32
/// holding `glyphs` (sorted by glyph id) as PNGs (image format 17), through one index subtable
/// of format 1 that spans the first to the last glyph; the glyphs between them have no bitmap.
pub(crate) fn cbdt_strike(ppem: u8, glyphs: &[CbdtGlyph<'_>]) -> (Vec<u8>, Vec<u8>) {
    cbdt_strike_of(ppem, 32, 17, glyphs)
}

/// [`cbdt_strike`] with the strike's bit depth and the glyphs' image format (17, or 1 for
/// pixels stored as they are) as given.
pub(crate) fn cbdt_strike_of(
    ppem: u8,
    bit_depth: u8,
    format: u16,
    glyphs: &[CbdtGlyph<'_>],
) -> (Vec<u8>, Vec<u8>) {
    let (first, last) = (glyphs[0].glyph, glyphs[glyphs.len() - 1].glyph);
    let mut cbdt = vec![0, 3, 0, 0];
    let mut offsets = Vec::new();
    for id in first..=last {
        offsets.push(cbdt.len() as u32 - 4);
        if let Some(g) = glyphs.iter().find(|g| g.glyph == id) {
            cbdt.extend([g.h, g.w, g.bearing_x as u8, g.bearing_y as u8, g.w]);
            if format == 17 {
                cbdt.extend((g.data.len() as u32).to_be_bytes());
            }
            cbdt.extend(g.data);
        }
    }
    offsets.push(cbdt.len() as u32 - 4);
    let mut cblc = vec![0, 3, 0, 0];
    cblc.extend(1u32.to_be_bytes());
    let array_offset = 8 + 48u32;
    let subtable_len = 8 + 4 * offsets.len() as u32;
    cblc.extend(array_offset.to_be_bytes());
    cblc.extend((8 + subtable_len).to_be_bytes());
    cblc.extend(1u32.to_be_bytes());
    cblc.extend(0u32.to_be_bytes());
    cblc.extend([0u8; 24]);
    cblc.extend(first.to_be_bytes());
    cblc.extend(last.to_be_bytes());
    cblc.extend([ppem, ppem, bit_depth, 1]);
    cblc.extend(first.to_be_bytes());
    cblc.extend(last.to_be_bytes());
    cblc.extend(8u32.to_be_bytes());
    cblc.extend(1u16.to_be_bytes());
    cblc.extend(format.to_be_bytes());
    cblc.extend(4u32.to_be_bytes());
    for o in offsets {
        cblc.extend(o.to_be_bytes());
    }
    (cblc, cbdt)
}

/// `base` with [`cbdt_strike`]'s tables.
pub(crate) fn with_cbdt(base: &[u8], ppem: u8, glyphs: &[CbdtGlyph<'_>]) -> Vec<u8> {
    use crate::test_support::with_table;
    let (cblc, cbdt) = cbdt_strike(ppem, glyphs);
    with_table(&with_table(base, b"CBDT", &cbdt), b"CBLC", &cblc)
}

/// One entry of an `sbix` strike: the glyph, its origin offset, its graphic type and its data
/// (a PNG for `png `, a glyph id for `dupe`).
pub(crate) struct SbixEntry<'a> {
    pub glyph: u16,
    pub origin: (i16, i16),
    pub kind: [u8; 4],
    pub data: &'a [u8],
}

impl<'a> SbixEntry<'a> {
    /// `png` for `glyph` at the origin.
    pub(crate) fn png(glyph: u16, png: &'a [u8]) -> Self {
        Self {
            glyph,
            origin: (0, 0),
            kind: *b"png ",
            data: png,
        }
    }
}

/// An `sbix` table (version 1, flags 1) of a font of `num_glyphs` glyphs, one strike per
/// `(ppem, entries)` in the order given.
pub(crate) fn sbix_strikes(num_glyphs: u16, strikes: &[(u16, &[SbixEntry<'_>])]) -> Vec<u8> {
    let mut t = Vec::new();
    t.extend(1u16.to_be_bytes());
    t.extend(1u16.to_be_bytes());
    t.extend((strikes.len() as u32).to_be_bytes());
    let mut bodies = Vec::new();
    for (ppem, entries) in strikes {
        let mut strike = Vec::new();
        strike.extend(ppem.to_be_bytes());
        strike.extend(72u16.to_be_bytes());
        let header = 4 + 4 * (usize::from(num_glyphs) + 1);
        let mut data = Vec::new();
        let mut offsets = Vec::new();
        for g in 0..num_glyphs {
            offsets.push((header + data.len()) as u32);
            if let Some(e) = entries.iter().find(|e| e.glyph == g) {
                data.extend(e.origin.0.to_be_bytes());
                data.extend(e.origin.1.to_be_bytes());
                data.extend(e.kind);
                data.extend(e.data);
            }
        }
        offsets.push((header + data.len()) as u32);
        for o in offsets {
            strike.extend(o.to_be_bytes());
        }
        strike.extend(data);
        bodies.push(strike);
    }
    let mut at = 8 + 4 * strikes.len();
    for body in &bodies {
        t.extend((at as u32).to_be_bytes());
        at += body.len();
    }
    for body in bodies {
        t.extend(body);
    }
    t
}

pub(crate) fn be16(t: &[u8], at: usize) -> usize {
    usize::from(u16::from_be_bytes([t[at], t[at + 1]]))
}

pub(crate) fn be32(t: &[u8], at: usize) -> usize {
    u32::from_be_bytes([t[at], t[at + 1], t[at + 2], t[at + 3]]) as usize
}

/// The tables of a single-face font, by tag, in directory order.
pub(crate) fn tables(font: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    (0..be16(font, 4))
        .map(|t| {
            let rec = 12 + 16 * t;
            let mut tag = [0; 4];
            tag.copy_from_slice(&font[rec..rec + 4]);
            let (at, len) = (be32(font, rec + 8), be32(font, rec + 12));
            (tag, font[at..at + len].to_vec())
        })
        .collect()
}

/// A single-face font of `tables`, which are sorted by tag. Checksums stay 0: no reader
/// here checks them.
pub(crate) fn font_of(mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|t| t.0);
    let mut out = 0x0001_0000u32.to_be_bytes().to_vec();
    out.extend((tables.len() as u16).to_be_bytes());
    out.extend([0u8; 6]);
    let head = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, bytes) in &tables {
        out.extend(tag);
        out.extend(0u32.to_be_bytes());
        out.extend(((head + body.len()) as u32).to_be_bytes());
        out.extend((bytes.len() as u32).to_be_bytes());
        body.extend(bytes);
        while !body.len().is_multiple_of(4) {
            body.push(0);
        }
    }
    out.extend(body);
    out
}

/// A `name` table (format 0) with one Windows Unicode record: the family name.
pub(crate) fn name_table(family: &str) -> Vec<u8> {
    let text: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut t = Vec::new();
    for v in [0u16, 1, 6 + 12, 3, 1, 0x409, 1, text.len() as u16, 0] {
        t.extend(v.to_be_bytes());
    }
    t.extend(text);
    t
}

/// A Type 2 charstring number: the one-byte, two-byte and `28` (16-bit) forms.
pub(crate) fn cs_number(v: i32) -> Vec<u8> {
    match v {
        -107..=107 => vec![(v + 139) as u8],
        108..=1131 => vec![(((v - 108) >> 8) + 247) as u8, ((v - 108) & 0xFF) as u8],
        -1131..=-108 => vec![(((-v - 108) >> 8) + 251) as u8, ((-v - 108) & 0xFF) as u8],
        _ => {
            let mut b = vec![28];
            b.extend((v as i16).to_be_bytes());
            b
        }
    }
}

/// A square of 500 units at (100, 100), as a Type 2 charstring.
pub(crate) fn square_charstring() -> Vec<u8> {
    let mut c = Vec::new();
    for (args, op) in [
        (&[100, 100][..], 21u8),
        (&[500, 0][..], 5),
        (&[0, 500][..], 5),
        (&[-500, 0][..], 5),
    ] {
        for &a in args {
            c.extend(cs_number(a));
        }
        c.push(op);
    }
    c.push(14);
    c
}

/// A `CFF ` INDEX of `items`, with 4-byte offsets.
pub(crate) fn cff_index(items: &[Vec<u8>]) -> Vec<u8> {
    if items.is_empty() {
        return vec![0, 0];
    }
    let mut out = (items.len() as u16).to_be_bytes().to_vec();
    out.push(4);
    let mut at = 1u32;
    out.extend(at.to_be_bytes());
    for item in items {
        at += item.len() as u32;
        out.extend(at.to_be_bytes());
    }
    for item in items {
        out.extend(item);
    }
    out
}

/// The Latin fixture with `CFF ` outlines in place of `glyf`: every glyph is `endchar` (no
/// outline) but those `charstrings` names, which take the given Type 2 charstring.
pub(crate) fn cff_font(charstrings: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut tables: Vec<_> = tables(&latin_bytes())
        .into_iter()
        .filter(|t| &t.0 != b"glyf" && &t.0 != b"loca")
        .collect();
    let maxp = tables.iter().position(|t| &t.0 == b"maxp").expect("maxp");
    let glyphs = be16(&tables[maxp].1, 4) as u16;
    let mut maxp_05 = 0x0000_5000u32.to_be_bytes().to_vec();
    maxp_05.extend(glyphs.to_be_bytes());
    tables[maxp].1 = maxp_05;
    let strings: Vec<Vec<u8>> = (0..glyphs)
        .map(|g| {
            charstrings
                .iter()
                .find(|c| c.0 == g)
                .map_or(vec![14], |c| c.1.clone())
        })
        .collect();
    let int = |v: u32| {
        let mut b = vec![29];
        b.extend(v.to_be_bytes());
        b
    };
    // Header, Name INDEX ("F"), Top DICT INDEX (one 17-byte dict), String and Global Subr
    // INDEXes (empty): 36 bytes, then the CharStrings INDEX, then an empty Private DICT.
    let charstrings_at = 36u32;
    let index = cff_index(&strings);
    let private_at = charstrings_at + index.len() as u32;
    let mut dict = int(charstrings_at);
    dict.push(17);
    dict.extend(int(0));
    dict.extend(int(private_at));
    dict.push(18);
    let mut cff = vec![1, 0, 4, 1];
    cff.extend([0, 1, 1, 1, 2, b'F']);
    cff.extend([0, 1, 1, 1, 1 + dict.len() as u8]);
    cff.extend(dict);
    cff.extend([0, 0, 0, 0]);
    assert_eq!(cff.len(), charstrings_at as usize);
    cff.extend(index);
    tables.push((*b"CFF ", cff));
    let mut font = font_of(tables);
    font[..4].copy_from_slice(b"OTTO");
    font
}
