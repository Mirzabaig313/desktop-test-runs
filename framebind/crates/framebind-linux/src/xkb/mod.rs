//! `libxkbcommon`, which gives the compositor's keymap and the user's compose table a meaning,
//! behind the traits of `wayland::keyboard`. The library is found at run time with `dlopen`
//! (`xkbcommon-dl`), so a machine without it has no keyboard and not a binary that does not load.
//!
//! What builds on every Unix, with its tests: the mapping of the keymap's file (`keymap_file`)
//! and the choice of the locale (`locale`). `layout` and `compose` hold the library's calls and
//! build on Linux only.
//!
//! The library writes to standard error on its own. Its log level is set to its lowest
//! (`layout::Xkb::open`), which leaves its internal errors: those can quote names of a broken
//! keymap, never a key that was typed, since the calls for a key log nothing.

#[cfg(target_os = "linux")]
#[expect(unsafe_code, reason = "libxkbcommon's compose calls")]
mod compose;
#[cfg(any(target_os = "linux", all(test, unix)))]
#[expect(unsafe_code, reason = "the mmap and munmap of the keymap's file")]
mod keymap_file;
#[cfg(target_os = "linux")]
#[expect(unsafe_code, reason = "libxkbcommon's keymap and state calls")]
mod layout;
mod locale;

#[cfg(target_os = "linux")]
pub(crate) use keymap_file::MappedKeymap;
#[cfg(target_os = "linux")]
pub(crate) use layout::Xkb;
