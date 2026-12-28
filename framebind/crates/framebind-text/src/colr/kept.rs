//! Keeps the coverage of a glyph's outlines until the glyph is drawn. The costliest emoji paint
//! each of their outlines twice, in the same order.

use super::Affine;
use super::area::Area;
use crate::raster::outline::wipe_list;
use crate::wrap::reserve_wiped;

/// The fewest paints of a glyph whose masks are kept.
pub(super) const MIN_PAINTS: u64 = 512;

/// Bytes that may be kept for each paint of the glyph, less than counting the paints took
/// ([`super::budget`]).
pub(super) const KEPT_PAINT_BYTES: usize = 24;

/// Bytes that may be kept in addition for each pixel of the canvas, an eighth of what a layer
/// takes.
pub(super) const KEPT_PX_BYTES: usize = 2;

const SLOTS: usize = 512;

/// A 64-bit hash of what decides an outline's coverage: the outline, its transform and the box it
/// is cut to. A collision shows one shape for another. A font made to cause one spoils only its own
/// glyph.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct MaskKey(u64);

impl MaskKey {
    pub(super) fn new(glyph: u32, transform: Affine, within: Area) -> Self {
        let Affine { a, b, c, d, e, f } = transform;
        let numbers = [a, b, c, d, e, f].map(f32::to_bits);
        let (columns, rows) = (within.columns(), within.rows());
        let sides = [columns.start, columns.end, rows.start, rows.end];
        let mix = |h: u64, word: u32| {
            let h = (h ^ u64::from(word)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            h ^ (h >> 32)
        };
        MaskKey(numbers.into_iter().chain(sides).fold(mix(0, glyph), mix))
    }

    fn slot(self) -> usize {
        self.0 as usize % SLOTS
    }
}

#[derive(Clone, Copy)]
struct Kept {
    key: MaskKey,
    start: u32,
    /// Left, right, top and bottom.
    sides: [u16; 4],
}

const NOTHING: Kept = Kept {
    key: MaskKey(0),
    start: 0,
    sides: [0; 4],
};

impl Kept {
    fn area(self) -> Area {
        let [left, right, top, bottom] = self.sides.map(u32::from);
        Area::new(left..right, top..bottom)
    }
}

/// The masks kept, in the order they were made. Their shapes tell what text was shown, so they are
/// wiped.
pub(super) struct KeptMasks {
    kept: Vec<Kept>,
    bytes: Vec<u8>,
    /// For each slot, the index plus one of the first mask with that slot, or 0. Later masks of the
    /// slot are found only by the order.
    slots: Vec<u16>,
    /// The mask after the last one found, which is the next one asked for when a drawing repeats.
    next: usize,
    most_bytes: usize,
}

impl KeptMasks {
    /// For a glyph of `paints` paints on a canvas of `pixels`.
    pub(super) fn new(paints: u64, pixels: usize) -> Self {
        let most_bytes = if paints < MIN_PAINTS {
            0
        } else {
            paints as usize * KEPT_PAINT_BYTES + pixels * KEPT_PX_BYTES
        };
        KeptMasks {
            kept: Vec::new(),
            bytes: Vec::new(),
            slots: Vec::new(),
            next: 0,
            most_bytes,
        }
    }

    pub(super) fn find(&mut self, key: MaskKey) -> Option<(Area, &[u8])> {
        let is_key = |at: &usize| self.kept.get(*at).is_some_and(|kept| kept.key == key);
        let by_slot = || {
            let first = usize::from(*self.slots.get(key.slot())?);
            first.checked_sub(1).filter(is_key)
        };
        let at = Some(self.next).filter(is_key).or_else(by_slot)?;
        self.next = at + 1;
        let (area, start) = (self.kept[at].area(), self.kept[at].start as usize);
        Some((area, &self.bytes[start..start + area.pixels()]))
    }

    /// Keeps `mask`, the coverage of `area`, while there is room.
    pub(super) fn keep(&mut self, key: MaskKey, area: Area, mask: &[u8]) {
        let bytes = self.bytes.len() + mask.len();
        let index = self.kept.len() + 1;
        if bytes + index * size_of::<Kept>() > self.most_bytes || index > usize::from(u16::MAX) {
            return;
        }
        reserve_wiped(&mut self.kept, 1, NOTHING);
        reserve_wiped(&mut self.bytes, mask.len(), 0);
        self.slots.resize(SLOTS, 0);
        let (columns, rows) = (area.columns(), area.rows());
        self.kept.push(Kept {
            key,
            start: self.bytes.len() as u32,
            sides: [columns.start, columns.end, rows.start, rows.end].map(|side| side as u16),
        });
        self.bytes.extend_from_slice(mask);
        let slot = &mut self.slots[key.slot()];
        if *slot == 0 {
            *slot = index as u16;
        }
    }

    #[cfg(test)]
    pub(super) fn held_bytes(&self) -> usize {
        self.kept.len() * size_of::<Kept>() + self.bytes.len()
    }

    /// The bytes allocated for the records, the coverage and the slots.
    #[cfg(test)]
    pub(super) fn room_bytes(&self) -> [usize; 3] {
        [
            self.kept.capacity() * size_of::<Kept>(),
            self.bytes.capacity(),
            self.slots.capacity() * size_of::<u16>(),
        ]
    }
}

impl Drop for KeptMasks {
    fn drop(&mut self) {
        wipe_list(&mut self.kept, NOTHING);
        wipe_list(&mut self.bytes, 0);
        wipe_list(&mut self.slots, 0);
    }
}
