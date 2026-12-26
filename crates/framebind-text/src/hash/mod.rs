//! A fast, non-cryptographic hasher for the framework's own hot maps: glyph keys, element and
//! node ids, looked up for every glyph and element on every frame. Std's `HashMap` hashes with
//! SipHash, which resists chosen keys but cost a fifth of a frame's paint on a phone.
//!
//! The FxHash scheme (rustc's `rustc-hash` 2): each word is added to the state, which is then
//! multiplied by an odd constant; `finish` rotates, so the well-mixed high bits reach the low
//! bits a table indexes by. It is not keyed, so an attacker who chooses the keys can make them
//! collide: never use it for keys of unbounded variety from outside the framework, such as text
//! or user keys.
//!
//! Element and node ids are the framework's own. Glyph keys are not wholly so: their glyph ids
//! come from shaping note text, which an attacker can write. What bounds them is their domain:
//! at most 65,536 glyphs per font, times 4 sub-pixel buckets, at the sizes and weights on
//! screen, in a table the atlas's capacity keeps small (it evicts what does not fit). However
//! they collide, such a table cannot grow into a slow one.
//!
//! Icon keys are the framework's: a painter-made id and an even pixel size up to a quarter of
//! the atlas, in a map of their own beside the glyphs'. The painter's tables that make those
//! ids key compiled-in icon data (its address, or its path text), at most 1,024 entries each.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// The multiplier `rustc-hash` 2 uses: odd, with its bits spread evenly.
const K: u64 = 0xf135_7aea_2e62_a9c5;

/// See the [module](self) docs. Not for keys an attacker chooses.
#[derive(Clone, Copy, Default)]
pub struct FxHasher {
    hash: u64,
}

impl FxHasher {
    fn add(&mut self, word: u64) {
        self.hash = self.hash.wrapping_add(word).wrapping_mul(K);
    }
}

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.add(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let mut last = [0u8; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(last));
        }
        // The length ends the bytes, so "ab" then "c" and "a" then "bc" differ.
        self.add(bytes.len() as u64);
    }

    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }

    fn write_u16(&mut self, i: u16) {
        self.add(u64::from(i));
    }

    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }

    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }

    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }

    fn finish(&self) -> u64 {
        self.hash.rotate_left(26)
    }
}

/// Builds [`FxHasher`]s.
pub type FxBuildHasher = BuildHasherDefault<FxHasher>;
/// A `HashMap` with [`FxHasher`]: for framework-made keys only.
pub type FxHashMap<K, V> = HashMap<K, V, FxBuildHasher>;
/// A `HashSet` with [`FxHasher`]: for framework-made keys only.
pub type FxHashSet<T> = HashSet<T, FxBuildHasher>;

#[cfg(test)]
mod tests;
