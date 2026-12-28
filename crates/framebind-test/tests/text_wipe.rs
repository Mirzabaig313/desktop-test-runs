//! No block that a painter frees still holds text it laid out: a sensitive layout wipes the buffer
//! it shapes in, and `TextPainter::wipe` wipes the rest.
//!
//! Three forms of the text are watched:
//!
//! - its UTF-8 bytes,
//! - the items of harfrust's shaping buffer, 20 bytes each (a glyph id, a mask, a cluster and two
//!   more words),
//! - a code point as the four bytes of a `u32`, which can survive in the unused bytes of a
//!   cache entry.
//!
//! The second marker depends on harfrust's layout. If that changes, the control
//! `a_plain_painter_drop_frees_the_item_marker` fails.
//!
//! Some of harfrust's own memory cannot be wiped and is not covered: its digest and glyph set,
//! unused room in its lists, the font model's caches and the paint budget's tables.

use framebind_core::{EditBuffer, Rgba, Scene, TextPainter, TextStyle};
use framebind_test::free_spy::{FreeSpy, watch};
use framebind_test::painter;

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

const WORD: &str = "zorpwipemarker77";

/// The first item of the shaped [`LETTERS`]: glyph id 82 (`R`), mask 0, cluster 0, then the words 2
/// and 5.
const LETTERS: &str = "qqqqqqqq";
const FIRST_ITEM: &str = "R\0\0\0\0\0\0\0\0\0\0\0\u{2}\0\0\0\u{5}\0\0\0";

/// A character that the fixture font lacks, and its code point `U+5A4B` as four bytes.
const CHARACTERS: &str = "\u{5a4b}\u{5a4b}\u{5a4b}\u{5a4b}\u{5a4b}\u{5a4b}\u{5a4b}\u{5a4b}";
const CODE_POINT: &str = "KZ\0\0";

const INK: Rgba = Rgba(0, 0, 0, 255);

/// Lays out `text` as sensitive, draws it and wipes the painter. Returns the blocks freed with
/// `marker` in them.
fn freed_by_a_sensitive_layout(text: &'static str, marker: &'static str) -> u32 {
    let mut painter = painter();
    let style = TextStyle::new(17.0).with_sensitive(true);
    let ((), freed) = watch(marker, || {
        let layout = painter.layout(text, &style, None);
        let mut scene = Scene::default();
        painter.draw_layout(&mut scene, &layout, (0.0, 20.0), INK);
        drop(layout);
        painter.wipe();
    });
    freed
}

/// Lays out `text` as plain and draws it. Returns the blocks that `wipe` freed with `marker` in
/// them.
fn freed_by_the_wipe_of_plain_text(text: &'static str, marker: &'static str) -> u32 {
    let mut painter: TextPainter = painter();
    let layout = painter.layout(text, &TextStyle::new(17.0), None);
    let mut scene = Scene::default();
    painter.draw_layout(&mut scene, &layout, (0.0, 20.0), INK);
    let ((), freed) = watch(marker, || {
        drop(layout);
        painter.wipe();
    });
    freed
}

#[test]
fn the_item_marker_is_what_the_shaper_makes() {
    let font = framebind_text::Font::from_bytes(framebind_test::FIXTURE_FONT.to_vec(), 0)
        .expect("the fixture font parses");
    let glyphs = framebind_text::shape(&font, "q", 17.0);
    assert_eq!(glyphs[0].id, 82, "the glyph id the marker holds");
}

/// The control: without a wipe the watch sees the item marker.
#[test]
fn a_plain_painter_drop_frees_the_item_marker() {
    let mut painter = painter();
    let layout = painter.layout(LETTERS, &TextStyle::new(17.0), None);
    let ((), freed) = watch(FIRST_ITEM, || {
        drop(layout);
        drop(painter);
    });
    assert!(freed >= 1, "the marker no longer matches harfrust's items");
}

#[test]
fn a_sensitive_layout_frees_no_utf8_text() {
    assert_eq!(freed_by_a_sensitive_layout(WORD, WORD), 0);
}

#[test]
fn a_sensitive_layout_frees_no_shaped_items() {
    assert_eq!(freed_by_a_sensitive_layout(LETTERS, FIRST_ITEM), 0);
}

#[test]
fn a_wiped_painter_frees_no_plain_utf8_text() {
    assert_eq!(freed_by_the_wipe_of_plain_text(WORD, WORD), 0);
}

#[test]
fn a_wiped_painter_frees_no_plain_shaped_items() {
    assert_eq!(freed_by_the_wipe_of_plain_text(LETTERS, FIRST_ITEM), 0);
}

#[test]
fn a_wiped_painter_frees_no_cached_code_point() {
    assert_eq!(freed_by_the_wipe_of_plain_text(CHARACTERS, CODE_POINT), 0);
}

/// The buffer outlives the watch, because a plain one keeps its text in its own block.
#[test]
fn dropped_cut_text_frees_no_utf8_text() {
    let mut buffer = EditBuffer::new(WORD);
    buffer.select_all();
    let ((), freed) = watch(WORD, || {
        let cut = buffer.cut();
        assert_eq!(cut.len(), WORD.len());
        drop(cut);
    });
    assert_eq!(freed, 0);
    assert!(buffer.text().is_empty());
}
