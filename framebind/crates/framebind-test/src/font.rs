use framebind_core::TextPainter;
use framebind_text::Font;

/// The fixture font: M+ 1p Regular, subset to Basic Latin, Latin-1 and general punctuation, under
/// the SIL Open Font License 1.1 (`fonts/OFL.txt`).
///
/// Text in another script shapes to missing glyphs. For such text, pass your own [`TextPainter`] in
/// [`TestAppConfig::painter`](crate::TestAppConfig::painter).
pub const FIXTURE_FONT: &[u8] = include_bytes!("../fonts/MPLUS1p-Latin.ttf");

/// A [`TextPainter`] with [`FIXTURE_FONT`], for a test that builds its own `App`.
pub fn painter() -> TextPainter {
    TextPainter::new(
        Font::from_bytes(FIXTURE_FONT.to_vec(), 0).expect("the bundled fixture font parses"),
    )
}
