//! `libxkbcommon`: turns the compositor's keymap and the user's compose table into characters.
//! Loaded with `dlopen`, so an app without the library runs, but without a keyboard.
//!
//! The library logs to standard error by itself. At the lowest log level only its internal errors
//! are left, which can quote names from a broken keymap but never a typed key.

#[cfg(target_os = "linux")]
#[expect(unsafe_code, reason = "libxkbcommon's compose calls")]
mod compose;
#[cfg(any(target_os = "linux", all(test, unix)))]
mod keymap_file;
#[cfg(target_os = "linux")]
#[expect(unsafe_code, reason = "libxkbcommon's keymap and state calls")]
mod layout;
mod locale;

#[cfg(target_os = "linux")]
pub(crate) use keymap_file::read_keymap;
#[cfg(target_os = "linux")]
pub(crate) use layout::Xkb;

#[cfg(all(test, target_os = "linux"))]
mod tests;
