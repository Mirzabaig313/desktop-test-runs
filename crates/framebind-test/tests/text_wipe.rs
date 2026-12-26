//! Text that was laid out, drawn and wiped is in no block the painter frees: a sensitive layout
//! shapes in a buffer of its own and zeroes it, and `TextPainter::wipe` zeroes the kept one
//! before it drops it. The spy allocator is this binary's global allocator, so it is its own test
//! binary; `watch` counts the blocks freed holding a marker.
//!
//! Three forms of the text are watched:
//! - its UTF-8 bytes, which the painter keeps in paragraphs it wipes;
//! - the items of the shaper's buffer, which harfrust 0.16.2 lays out as 20 bytes each (the glyph
//!   id, a mask, the cluster, two more words), so the first item of a text of one letter is a
//!   marker of 20 bytes whose glyph id is that letter's in the fixture font;
//! - a code point, as the four bytes of a `u32`: a paragraph cache entry is a struct with enums
//!   in it, and the bytes under an enum's unused variant or an empty `Option` were once a
//!   character of its text (the stack slot they were built in held it).
//!
//! The item marker depends on harfrust's layout of an item. `a_plain_painter_drop_frees_the_item_marker`
//! is the control: a painter dropped without a wipe frees a block that holds it, so a harfrust
//! that lays items out differently fails there and does not leave the other tests passing
//! on nothing.
//!
//! What no call reaches stays out of this watch: harfrust's digest and glyph set, the room its
//! lists used past the most items a run showed, the caches of the font's old model and the paint
//! budget's tables (D-SEC-12).

use framebind_core::{EditBuffer, Rgba, Scene, TextPainter, TextStyle};
use framebind_test::free_spy::{FreeSpy, watch};
use framebind_test::painter;

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// The text, whose UTF-8 bytes are the marker.
const WORD: &str = "zorpwipemarker77";

/// Eight letters `q`, and the marker that is the first item of their shaped buffer: glyph id 82
/// (`R`), mask 0, cluster 0, then the words 2 and 5. A `'static` literal, so the test keeps no
/// heap copy of it.
const LETTERS: &str = "qqqqqqqq";
const FIRST_ITEM: &str = "R\0\0\0\0\0\0\0\0\0\0\0\u{2}\0\0\0\u{5}\0\0\0";

/// A character the fixture font lacks (`U+5A4B`), eight times, and its code point as four bytes:
/// the letters `KZ` and two zeros.
const CHARACTERS: &str = "\u{5a4b}\u{5a4b}\u{5a4b}\u{5a4b}\u{5a4b}\u{5a4b}\u{5a4b}\u{5a4b}";
const CODE_POINT: &str = "KZ\0\0";

const INK: Rgba = Rgba(0, 0, 0, 255);

/// How many blocks were freed holding `marker`, while `text` was laid out sensitive, drawn,
/// let go of and wiped.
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

/// How many blocks `wipe` freed holding `marker`, after `text` was laid out plain and drawn.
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

/// The marker of a shaped item is the first item of `LETTERS` in the fixture font.
#[test]
fn the_item_marker_is_what_the_shaper_makes() {
    let font = framebind_text::Font::from_bytes(framebind_test::FIXTURE_FONT.to_vec(), 0)
        .expect("the fixture font parses");
    let glyphs = framebind_text::shape(&font, "q", 17.0);
    assert_eq!(glyphs[0].id, 82, "the glyph id the marker holds");
}

/// The control of the item markers: with no wipe the buffer is freed as it is.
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

/// The buffer lives past the watch: a plain one keeps its text's bytes in its own block.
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
