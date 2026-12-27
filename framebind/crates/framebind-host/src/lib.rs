//! The host code every platform of Framebind shares: the app's config, the
//! platform-neutral core of the UI-thread host ([`host::HostCore`]), the render thread, the
//! surface slot, the plugin queue, the router and threads of plugins' platform halves written
//! in Rust ([`plugin_halves`]), mapped font files, strict UTF-16 decoding, the handle table,
//! the panic hook's neutral part, the page lock's neutral part, the accessibility pacing
//! ([`accessibility_pacing`]), the `ZeroOnFree` allocator, the whole-file check of a picture
//! ([`picture_format`]), the size a picture is decoded at ([`picture_size`]) and, on Unix
//! systems and Windows, the reader of the files an app's pictures name (`files::HostFiles`) and of
//! the app's own pictures (`assets::FolderAssets`). For the desktop hosts it also
//! holds the arming of the frame source ([`vsync_arm`]), the checked step from a window's size
//! and scale to the viewport ([`host::viewport`]), the guard around every callback from the
//! OS ([`boundary`]), the decisions of a sensitive clip's clear ([`clip_policy`]), the tables
//! from a platform's key codes to physical keys ([`key_codes`]), the driver between a desktop
//! window and the app ([`driver`]) and the places of an app's own folders ([`app_folders`]).
//!
//! # What is promised
//!
//! An app uses this crate through its platform's crate, which re-exports what an app needs:
//! [`AppConfig`], [`CaptureHiding`], [`ZeroOnFree`], [`ZeroOnFreeChoice`],
//! [`app_config::WindowIdentity`] and the exit codes [`CLOSED_EXIT_CODE`](app_config::CLOSED_EXIT_CODE),
//! [`START_REFUSED_EXIT_CODE`](app_config::START_REFUSED_EXIT_CODE) and
//! [`UNSUPPORTED_PLATFORM_EXIT_CODE`](app_config::UNSUPPORTED_PLATFORM_EXIT_CODE). Those follow the
//! [version promise](framebind_core#what-is-promised). Everything else here, and the methods whose doc
//! says so, is for Framebind's own crates and may change in any release.
//!
//! # The lab
//!
//! The Cargo feature `lab` holds what Framebind's own galleries measure with: the lab property and
//! its channels, the lab screens, and the renderer's checks (`framebind-render`'s feature of that
//! name). It is off by default, and an app leaves it off: then no such property, variable or
//! argument is read, whatever the app's config says. On, a config still has to allow the lab
//! override (`RendererConfig::with_lab_override`) before anything of it is read.
//!
//! # How it is built on
//!
//! A platform host crate builds on this one. `framebind-android` adds the JNI entry points, the
//! keyboard's codes and dead keys, the accessibility adapter, the system font list, the logcat
//! sink, the panic hook's logcat sink, the page lock's kernel calls, and its `app!` macro. What
//! a platform adds reaches the core through two seams: [`host::AccessibilitySync`] and
//! [`host::AccentHold`].
//!
//! Outside tests, `unsafe` in this crate is in `mapped_file/mmap/mod.rs` (`mmap`),
//! `page_lock/windows.rs` (`VirtualLock`, `VirtualUnlock`, the working set's calls),
//! `thread_name/mod.rs` (`prctl`, on Android only), `zero_on_free/mod.rs` (the allocator's
//! `GlobalAlloc` impl), `zero_on_free/huge_pages.rs` (`madvise`, on Linux only) and `testing.rs`
//! (the counting allocator's `GlobalAlloc` impl, which only a test binary installs).
//! `handles/mod.rs` holds `register`, an `unsafe fn` whose duty is stated there.

// Clippy flags every `thread_local!` on Android as "can be made `const`", even one already
// `const { .. }`: the macro expands to the OS-key implementation there and the lint misreads
// it. The host's clippy still runs the lint on the same code.
#![cfg_attr(
    target_os = "android",
    allow(
        clippy::missing_const_for_thread_local,
        reason = "false positive on Android; the host's clippy still checks it"
    )
)]

pub mod accessibility_pacing;
pub mod app_config;
pub mod app_folders;
#[cfg(any(unix, windows))]
pub mod assets;
pub mod boundary;
pub mod clip_policy;
pub mod driver;
#[cfg(any(unix, windows))]
pub mod files;
pub mod handles;
pub mod host;
pub mod key_codes;
#[cfg(any(test, feature = "lab"))]
pub mod lab_property;
pub mod mapped_file;
pub mod page_lock;
pub mod panic_hook;
pub mod picture_format;
pub mod picture_size;
pub mod plugin_halves;
pub mod plugin_native;
pub mod render_thread;
pub mod statistics;
pub mod surface;
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "reached only by the render thread, which Android builds and tests use"
    )
)]
mod thread_name;
pub mod utf16;
pub mod vsync_arm;
mod zero_on_free;

#[cfg(any(test, feature = "lab"))]
pub use app_config::LabScreen;
pub use app_config::{AppConfig, CaptureHiding, ZeroOnFreeChoice};
pub use zero_on_free::ZeroOnFree;

#[cfg(test)]
mod test_support;
pub mod testing;

/// The tests of this crate count heap operations over the system allocator.
#[cfg(test)]
#[global_allocator]
static COUNTING: testing::heap::Counting<std::alloc::System> =
    testing::heap::Counting::new(std::alloc::System);
