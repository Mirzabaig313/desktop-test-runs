//! The fixture font of this crate's tests, and the driver's fixture with the Linux shell's input.

use framebind_host::AppConfig;
use framebind_text::{Font, FontCollection};

use crate::shell_input::{FIELD_KEYS, LinuxInput};
use framebind_host::driver::testing;

const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

/// The app id these tests give the process, which takes one.
#[cfg(target_os = "linux")]
pub(crate) const APP_ID: &str = "dev.framebind.hosttest";

/// Held by a test that sets [`APP_ID`] or looks whether it is set.
#[cfg(target_os = "linux")]
pub(crate) static APP_ID_TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
