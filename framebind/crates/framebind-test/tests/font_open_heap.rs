//! The heap operations of opening a font. The open builds the font model and shapes a short text to
//! probe it, so part of the first shaping's cost is here and not in `shaping_heap.rs`.

use framebind_test::FIXTURE_FONT;
use framebind_test::heap::{CountingAllocator, MUTEX_BOX_OPS, count};
use framebind_text::Font;

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// M+ 1p Regular in full: Latin, Cyrillic and Japanese.
const FULL_FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

/// `Font::from_bytes` on the fixture font. It locks one new `Mutex`, the font model's.
const LATIN_OPEN_OPS: u64 = 45 + MUTEX_BOX_OPS;

/// `Font::from_bytes` on [`FULL_FONT`].
const FULL_OPEN_OPS: u64 = 73 + MUTEX_BOX_OPS;

/// The heap operations of opening face 0 of `bytes`, without the copy of the bytes and the drop of
/// the font.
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
