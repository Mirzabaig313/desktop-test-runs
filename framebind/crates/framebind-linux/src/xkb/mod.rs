//! `libxkbcommon`, which gives the compositor's keymap and the user's compose table a meaning,
//! behind the traits of `wayland::keyboard`. The library is found at run time with `dlopen`
//! (`xkbcommon-dl`), so a machine without it has no keyboard and not a binary that does not load.
//!
//! What builds on every Unix, with its tests: the read of the keymap's file (`keymap_file`) and
//! the choice of the locale (`locale`). `layout` and `compose` hold the library's calls and build
//! on Linux only, as do their tests, which run against the installed library.
//!
//! The library writes to standard error on its own. Its log level is set to its lowest
//! (`layout::Xkb::open`), which leaves its internal errors: those can quote names of a broken
//! keymap, never a key that was typed, since the calls for a key log nothing.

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
