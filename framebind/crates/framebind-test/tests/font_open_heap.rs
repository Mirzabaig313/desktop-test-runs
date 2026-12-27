//! The heap operations of opening one font: the pre-pass and the font model with its load probe
//! (the model built and a short text shaped once). A change to what an open does re-records
//! them, and reads the first shaping's cold count (`shaping_heap.rs`) together with them: the
//! probe does part of the first shaping's work at the open. The counting allocator is this
//! binary's global allocator, so it is its own test binary.

use framebind_test::FIXTURE_FONT;
use framebind_test::heap::{CountingAllocator, MUTEX_BOX_OPS, count};
use framebind_text::Font;

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// M+ 1p Regular in full (Latin, Cyrillic and Japanese; 1.7 MB), the gallery's font.
const FULL_FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

/// The heap operations of `Font::from_bytes` on the fixture font (M+ 1p, Latin only). Recorded
/// 2026-12-21 (debug, aarch64-apple-darwin; the model on read-fonts 0.47.0 and harfrust
/// 0.16.2): 40 of them are the probe's shaping. It was 56 (2026-12-12) while an open also built
/// a rustybuzz 0.20.1 face, as a check that no table panics it, and a swash 0.2.10 view of the
/// font; those left with the crates, and the 10 operations were theirs. The one lock an open
/// takes for the first time is the font model's (`font/probe.rs`), so it is 46 on Apple systems
/// and 45 on the others.
const LATIN_OPEN_OPS: u64 = 45 + MUTEX_BOX_OPS;

/// The heap operations of `Font::from_bytes` on [`FULL_FONT`], recorded as
/// [`LATIN_OPEN_OPS`]: 68 of them are the probe's shaping. It was 104: the rustybuzz face reads
/// every `GSUB` and `GPOS` lookup, which the full font has more of, so 30 were theirs.
const FULL_OPEN_OPS: u64 = 73 + MUTEX_BOX_OPS;

/// The heap operations of opening face 0 of `bytes`; the copy of the bytes is made before
/// counting and the font is dropped after it.
fn open_ops(bytes: &[u8]) -> u64 {
    let owned = bytes.to_vec();
    let (font, n) = count(|| Font::from_bytes(owned, 0));
    assert!(font.is_ok(), "the font opens");
    n
}

#[test]
fn opening_the_fixture_font_is_pinned() {
    assert_eq!(open_ops(FIXTURE_FONT), LATIN_OPEN_OPS);
}

#[test]
fn opening_the_full_font_is_pinned() {
    assert_eq!(open_ops(FULL_FONT), FULL_OPEN_OPS);
}
