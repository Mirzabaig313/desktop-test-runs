//! The fixture font of this crate's tests, and the driver's fixture with the Linux shell's input.

use framebind_host::AppConfig;
use framebind_text::{Font, FontCollection};

use crate::shell_input::{FIELD_KEYS, LinuxInput};
use framebind_host::driver::testing;

const FONT: &[u8] = include_bytes!("../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

/// The fixture font as the one font of a collection.
pub(crate) fn fonts() -> FontCollection {
    FontCollection::single(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// The driver's fixture with the Linux shell's input.
pub(crate) type Fixture = testing::Fixture<LinuxInput>;

/// A driver of `config`'s app with the Linux shell's input.
pub(crate) fn fixture_of(config: AppConfig) -> Fixture {
    testing::fixture_with(fonts(), config, FIELD_KEYS, LinuxInput::default())
}

/// A driver of the gallery with the Linux shell's input.
pub(crate) fn gallery() -> Fixture {
    fixture_of(AppConfig::new(framebind_gallery::gallery))
}
