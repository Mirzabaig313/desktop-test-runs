//! The fixture font of this crate's tests.

use framebind_text::Font;

const FONT: &[u8] = include_bytes!("../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

pub fn font() -> Font {
    Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses")
}
