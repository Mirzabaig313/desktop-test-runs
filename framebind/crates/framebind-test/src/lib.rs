//! The test harness for apps, widgets and plugins built on Framebind.
//!
//! Add it under `[dev-dependencies]`, never `[dependencies]`: it carries a fixture font and test
//! code that an app does not need. [`TestApp`] owns one `App`, a fake clock and a font; it draws
//! frames, settles with a bound, and finds what an app shows by reading its accessibility tree.
//! It uses `framebind-core`, `framebind-text`, `accesskit` and `accesskit_consumer` only.
//!
//! The `src/` unit tests of `framebind-core`, `framebind-text`, `framebind-layout` and
//! `framebind-render` cannot use it: a crate's unit tests are a second build of that crate, so
//! the harness's `App` is a different type from theirs. Their integration tests under `tests/`
//! can.

#![deny(unsafe_code)]
#![warn(missing_docs)]

mod accessibility;
mod app;
mod finder;
mod font;
#[expect(
    unsafe_code,
    reason = "the spy allocator implements the unsafe trait GlobalAlloc; with the counting allocator, these are the crate's only unsafe code"
)]
pub mod free_spy;
#[expect(
    unsafe_code,
    reason = "the counting allocator implements the unsafe trait GlobalAlloc; with the spy allocator, these are the crate's only unsafe code"
)]
pub mod heap;
pub mod images;
mod native;
pub mod plugin;
mod pointer;
mod steady;
pub mod wire_vectors;

/// The tree's types, so a test needs no `accesskit` dependency of its own.
pub use accesskit;
pub use app::{FRAME_NS, MAX_SETTLE_FRAMES, TestApp, TestAppConfig};
pub use finder::{Finder, FoundNode};
pub use font::{FIXTURE_FONT, painter};
pub use framebind_core::plugin::TestNative;
