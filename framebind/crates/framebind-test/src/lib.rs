//! The test harness for apps, widgets and plugins built on Framebind.
//!
//! Add it under `[dev-dependencies]`, never `[dependencies]`: it carries a fixture font and test
//! code that an app does not need. [`TestApp`] owns one `App`, a fake clock and a font; it draws
//! frames, settles with a bound, and finds what an app shows by reading its accessibility tree.
//! It uses `framebind-core`, `framebind-text`, `accesskit` and `accesskit_consumer` only.
//!
//! ```
//! use framebind_core::{BuildCx, Dimension, ElementId, LayoutStyle, Role, Semantics, View, signal};
//! use framebind_test::{Finder, TestApp};
//!
//! /// A button that says how often it was tapped.
//! fn counter() -> impl View {
//!     let taps = signal(0_u32);
//!     move |cx: &mut BuildCx| -> ElementId {
//!         let button = cx.element();
//!         cx.bind_layout(button, || LayoutStyle {
//!             width: Dimension::Dp(120.0),
//!             height: Dimension::Dp(48.0),
//!             ..LayoutStyle::default()
//!         });
//!         cx.bind_semantics(button, move || Semantics {
//!             role: Role::Button,
//!             label: Some(format!("Taps: {}", taps.get())),
//!             ..Semantics::default()
//!         });
//!         cx.on_tap(button, move || taps.update(|n| *n += 1));
//!         button
//!     }
//! }
//!
//! // In an app this is the body of a `#[test]` function.
//! let mut app = TestApp::new(counter);
//! app.tap(&Finder::label("Taps: 0"));
//! app.settle();
//! assert!(app.shows(&Finder::label("Taps: 1")));
//! ```
//!
//! The `src/` unit tests of `framebind-core`, `framebind-text`, `framebind-layout` and
//! `framebind-render` cannot use it: a crate's unit tests are a second build of that crate, so
//! the harness's `App` is a different type from theirs. Their integration tests under `tests/`
//! can.

#![deny(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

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
