//! The host code that Framebind's platforms share: the app's config, the core of the UI-thread host
//! ([`host::HostCore`]), the render thread, the plugin queue and the threads of plugins' Rust
//! halves ([`plugin_halves`]), and for desktops the driver between a window and the app
//! ([`driver`]).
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
//! The Cargo feature `lab` is for measuring Framebind's own galleries: the lab property and its
//! channels, the lab screens, and the renderer's checks. It is off by default, and without it no
//! such property, variable or argument is read. With it, a config still has to allow the override
//! (`RendererConfig::with_lab_override`).
//!
//! # How it is built on
//!
//! Each platform has a host crate on top of this one, such as `framebind-android`. It adds the
//! entry points, the input codes, the fonts and the log, and plugs into the core through
//! [`host::AccessibilitySync`] and [`host::AccentHold`].

// The macro expands to an OS key on Android, and the lint asks for `const` there even where it is
// already used.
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
pub use app_config::{AppConfig, ZeroOnFreeChoice};
pub use framebind_core::CaptureHiding;
pub use zero_on_free::ZeroOnFree;

#[cfg(test)]
mod test_support;
pub mod testing;

/// The tests count heap operations.
#[cfg(test)]
#[global_allocator]
static COUNTING: testing::heap::Counting<std::alloc::System> =
    testing::heap::Counting::new(std::alloc::System);
