#![forbid(unsafe_code)]
//! A widget pack built on the public API of `framebind-core`, `framebind-widgets` and a plugin
//! crate, as an example for your own.
//!
//! - [`strength_meter`]: a bar that shows a password's strength, drawn on a canvas.
//! - [`sparkline`]: a small line chart.
//! - [`device_badge`]: a line of text that shows the answer of a plugin.
//!
//! The widgets follow `docs/component-contract.md`: they take colours from the theme's roles, have
//! an accessibility role and a label, follow dark mode, font scale and bold text without a rebuild,
//! and allocate nothing per frame at rest.

mod badge;
mod meter;
mod sparkline;

pub use badge::{DeviceBadge, device_badge};
pub use meter::{MAX_STRENGTH, StrengthMeter, strength_meter};
pub use sparkline::{Sparkline, sparkline};

#[cfg(test)]
mod tests;
