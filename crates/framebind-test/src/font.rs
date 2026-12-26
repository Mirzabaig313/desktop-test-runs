//! The bundled fixture font, and a text painter made from it.

use framebind_core::TextPainter;
use framebind_text::Font;

/// The bytes of the fixture font: M+ 1p Regular, subset to Basic Latin, Latin-1 and general
/// punctuation (SIL Open Font License 1.1; `fonts/OFL.txt` and `fonts/README.md` travel with
/// it).
///
/// It covers Latin only: text in another script shapes to missing glyphs. A test of such text
/// builds its own [`TextPainter`] and passes it in [`TestAppConfig::painter`](crate::TestAppConfig::painter).
pub const FIXTURE_FONT: &[u8] = include_bytes!("../fonts/MPLUS1p-Latin.ttf");

/// A [`TextPainter`] over [`FIXTURE_FONT`], for a test that builds its own `App`. The bundled
/// font always parses: this crate's tests check it.
pub fn painter() -> TextPainter {
    TextPainter::new(
        Font::from_bytes(FIXTURE_FONT.to_vec(), 0).expect("the bundled fixture font parses"),
    )
}
