//! The fixture font of this crate's tests, and the driver's fixture with the Windows input.

use framebind_host::AppConfig;
use framebind_host::driver::testing;
use framebind_text::{Font, FontCollection};

use crate::input::{FIELD_KEYS, WindowsInput};

const LATIN: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Latin.ttf");

/// The fixture font as the one font of a collection.
pub(crate) fn fonts() -> FontCollection {
    FontCollection::single(Font::from_bytes(LATIN.to_vec(), 0).expect("fixture font parses"))
}

/// A driver of the gallery with the Windows input and field keys.
pub(crate) fn gallery() -> testing::Fixture<WindowsInput> {
    let config = AppConfig::new(framebind_gallery::gallery);
    testing::fixture_with(fonts(), config, FIELD_KEYS, WindowsInput::new())
}
