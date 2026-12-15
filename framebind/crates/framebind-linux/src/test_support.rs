//! The fixture font of this crate's tests.

use framebind_text::{Font, FontCollection};

const FONT: &[u8] = include_bytes!("../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

/// The fixture font as the one font of a collection.
pub(crate) fn fonts() -> FontCollection {
    FontCollection::single(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}
