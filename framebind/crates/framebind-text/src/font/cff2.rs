//! The `CFF2` table's item variation store, read for the one bound the pre-pass puts on it.
//!
//! A `blend` operator in a charstring walks every region index of the data subtable the glyph
//! uses, even when it blends no value, and read-fonts allows a glyph 1,000,000 operations: a
//! store whose subtable names 32,000 regions makes one glyph cost about a minute, and one of 511
//! (the most a `blend` that changes a value can use) about a second. read-fonts' own readers are
//! checked reads and never panic on the store, so this bounds time only.

use super::{be16, be32};

/// The most region indexes one data subtable of a `CFF2` store may name (a count). The system's
/// own variable `CFF2` font (SF India, nine faces) names at most 5, so 64 leaves real fonts a wide
/// margin while a glyph of a hostile store stays far below the second that 511 regions cost (the
/// maintainer's choice, 2026-12-21).
pub(super) const MAX_REGION_INDEXES: u16 = 64;

/// The offset, from the start of `table` (a `CFF2` table), of the variation store its top DICT
/// names (operator 24), if it names one that the top DICT's operands give plainly.
fn store_offset(table: &[u8]) -> Option<usize> {
    let header = usize::from(*table.get(2)?);
    let end = header.checked_add(usize::from(be16(table, 3)?))?;
    let dict = table.get(header..end)?;
    let mut at = 0;
    let mut operand = None;
    while at < dict.len() {
        let b0 = dict[at];
        at += 1;
        match b0 {
            28 => {
                operand = Some(i32::from(be16(dict, at)? as i16));
                at += 2;
            }
            29 => {
                operand = Some(be32(dict, at)? as i32);
                at += 4;
            }
            // A real number: nibbles up to one that is 0xF.
            30 => {
                loop {
                    let b = *dict.get(at)?;
                    at += 1;
                    if b >> 4 == 0xF || b & 0xF == 0xF {
                        break;
                    }
                }
                operand = None;
            }
            32..=246 => operand = Some(i32::from(b0) - 139),
            247..=254 => {
                let b1 = i32::from(*dict.get(at)?);
                at += 1;
                let b0 = i32::from(b0);
                operand = Some(if b0 < 251 {
                    (b0 - 247) * 256 + b1 + 108
                } else {
                    -(b0 - 251) * 256 - b1 - 108
                });
            }
            // The first byte of a two-byte operator.
            12 => {
                at += 1;
                operand = None;
            }
            24 => return operand.and_then(|offset| usize::try_from(offset).ok()),
            _ => operand = None,
        }
    }
    None
}

/// Whether every data subtable of the variation store of `table` (a `CFF2` table) names at most
/// [`MAX_REGION_INDEXES`] regions. A table with no store, or one this cannot read, passes: the
/// readers refuse it or have nothing to walk. One read per subtable.
pub(super) fn region_indexes_fit(table: &[u8]) -> bool {
    let Some(at) = store_offset(table) else {
        return true;
    };
    // The store follows its 2-byte length: format 1, the region list offset, then the count of
    // data subtables and their offsets from the store's start.
    let Some(store) = table.get(at.saturating_add(2)..) else {
        return true;
    };
    let Some(count) = be16(store, 6) else {
        return true;
    };
    (0..usize::from(count)).all(|i| {
        let subtable = be32(store, 8 + 4 * i).map(|o| o as usize);
        // The data subtable: item count, word delta count, then the region index count.
        subtable
            .and_then(|at| be16(store, at.checked_add(4)?))
            .is_none_or(|indexes| indexes <= MAX_REGION_INDEXES)
    })
}
