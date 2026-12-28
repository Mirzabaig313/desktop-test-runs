//! The one `cmap` subtable the shaper maps characters through, for
//! [`Coverage::of`](super::Coverage).

use read_fonts::tables::cmap::{Cmap, Cmap0, Cmap4, Cmap6, Cmap10};
use read_fonts::tables::name::MacRomanMapping;
use read_fonts::{FontData, FontRead};

use super::{cmap_work, has_bit, mark_subtable, set_bits};
use crate::font::{be16, be32};

/// Sets the bits of the code points the shaper maps to a glyph through `cmap`, or through a `DMAP`
/// table read as one. `bits` must hold this table's code points only, because the symbol rule reads
/// them back.
///
/// harfrust reads only the subtable that `best_subtable` chooses, so the other records do not
/// count. A chosen subtable that cannot be read sets no bit.
pub(super) fn mark_chosen(cmap: &Cmap<'_>, bits: &mut [u64]) {
    let Some((_, record, _)) = cmap.best_subtable() else {
        return;
    };
    let raw = cmap.offset_data().as_bytes();
    let offset = record.subtable_offset().to_u32();
    let Some(sub) = subtable_at(raw, offset) else {
        return;
    };
    cmap_work(1);
    mark_subtable(raw, offset as usize, sub, bits);
    if record.is_symbol() {
        retry_symbol(bits);
    } else if record.is_mac_roman() {
        mac_roman_to_unicode(bits);
    }
}

/// The shaper looks up a code point up to U+00FF that a symbol subtable does not map again at
/// U+F000 more.
fn retry_symbol(bits: &mut [u64]) {
    for c in 0..=0xFF_u32 {
        if has_bit(bits, 0xF000 + c) {
            set_bits(bits, c, c);
        }
    }
}

/// Turns the bits of a Mac Roman subtable from bytes into Unicode code points, as the shaper looks
/// them up.
fn mac_roman_to_unicode(bits: &mut [u64]) {
    let mut high = [false; 0x80];
    for (b, mapped) in (0x80..=0xFF_u8).zip(high.iter_mut()) {
        *mapped = has_bit(bits, u32::from(b));
    }
    // U+0080 starts a word of the bitset.
    bits[0x80 / 64..].fill(0);
    for (b, mapped) in (0x80..=0xFF_u8).zip(high) {
        let c = MacRomanMapping.decode(b);
        if mapped && MacRomanMapping.encode(c) == Some(b) {
            set_bits(bits, u32::from(c), u32::from(c));
        }
    }
}

/// A `cmap` subtable the shaper can choose, by its format.
pub(super) enum Subtable<'a> {
    Bytes(Cmap0<'a>),
    Segments(Cmap4<'a>),
    Trimmed(Cmap6<'a>),
    TrimmedArray(Cmap10<'a>),
    /// Format 12, or format 13 with `many_to_one`.
    Groups {
        many_to_one: bool,
    },
}

/// The subtable at `offset` in the raw `cmap` table, or `None` when it runs past the table or has a
/// format the shaper never chooses. read-fonts reads a short array as empty, so the counts are
/// checked here.
fn subtable_at(raw: &[u8], offset: u32) -> Option<Subtable<'_>> {
    let data = raw.get(offset as usize..)?;
    // `end` counts from the subtable's start.
    let fits = |end: Option<usize>| end.is_some_and(|end| end <= data.len());
    let count16 = |at: usize| be16(data, at).map(usize::from);
    let count32 = |at: usize| be32(data, at).map(|n| n as usize);
    let array = |count: Option<usize>, size: usize, from: usize| {
        fits(count.and_then(|n| n.checked_mul(size)?.checked_add(from)))
    };
    let read = FontData::new(data);
    match be16(data, 0)? {
        0 if fits(Some(6 + 256)) => Cmap0::read(read).ok().map(Subtable::Bytes),
        // At least one segment, and four arrays of them after a 16-byte header and pad.
        4 if array(count16(6).filter(|&x2| x2 >= 2).map(|x2| x2 / 2), 8, 16) => {
            Cmap4::read(read).ok().map(Subtable::Segments)
        }
        6 if array(count16(8), 2, 10) => Cmap6::read(read).ok().map(Subtable::Trimmed),
        10 if array(count32(16), 2, 20) => Cmap10::read(read).ok().map(Subtable::TrimmedArray),
        format @ (12 | 13) if array(count32(12), 12, 16) => Some(Subtable::Groups {
            many_to_one: format == 13,
        }),
        _ => None,
    }
}
