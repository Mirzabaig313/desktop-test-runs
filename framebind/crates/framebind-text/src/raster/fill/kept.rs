//! A list that is kept from one glyph to the next while it is small.

use std::ops::{Deref, DerefMut};

use crate::raster::outline::wipe_list;
use crate::wrap::wipe_vec;

/// How many times more room a large list gets each time. Room is not written until it is used.
const GROWTH: usize = 4;

/// A list of values that are all `zero` when nothing is drawn. It grows as far as a glyph needs;
/// one with room for more than `max_kept` is freed after the glyph, and the small one from
/// before comes back. A block that is left while it holds part of a shape is zeroed.
pub(super) struct Kept<T> {
    list: Vec<T>,
    /// The small list, all zero, put aside while a large one is in use.
    small: Vec<T>,
    max_kept: usize,
    zero: T,
}

impl<T: Copy> Kept<T> {
    pub(super) fn new(max_kept: usize, zero: T) -> Self {
        Kept {
            list: Vec::new(),
            small: Vec::new(),
            max_kept,
            zero,
        }
    }

    /// Makes the list at least `len` long, `len` being at most `most`, what the glyph can need.
    /// The first room is for `max_kept`, so that the glyphs that fit it never grow the list.
    #[inline]
    pub(super) fn grow(&mut self, len: usize, most: usize) {
        if self.list.len() < len {
            if self.list.capacity() < len {
                self.make_room(len, most);
            }
            self.list.resize(len, self.zero);
        }
    }

    fn make_room(&mut self, len: usize, most: usize) {
        // The steps start from `max_kept` and not from the room there is: a small mask can have cut
        // that to its own `most`, and a larger one on the same canvas then takes the next step.
        let mut room = self.max_kept;
        while room < len {
            room *= GROWTH;
        }
        if len > self.max_kept {
            room = room.min(most);
        }
        let mut new = Vec::with_capacity(room);
        new.extend_from_slice(&self.list);
        let mut old = std::mem::replace(&mut self.list, new);
        if old.capacity() > 0 {
            wipe_vec(&mut old, self.zero);
            if old.capacity() <= self.max_kept {
                self.small = old;
            }
        }
    }

    /// Frees a list that is too long to keep, all zero by now, for the small one.
    pub(super) fn free_large(&mut self) {
        if self.list.capacity() > self.max_kept {
            self.list = std::mem::take(&mut self.small);
        }
    }

    /// Zeroes both lists and frees them.
    pub(super) fn wipe(&mut self) {
        for list in [&mut self.list, &mut self.small] {
            wipe_list(list, self.zero);
            *list = Vec::new();
        }
    }

    /// The bytes both lists hold.
    #[cfg(test)]
    pub(super) fn held_bytes(&self) -> usize {
        (self.list.capacity() + self.small.capacity()) * size_of::<T>()
    }
}

impl<T> Deref for Kept<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.list
    }
}

impl<T> DerefMut for Kept<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.list
    }
}
