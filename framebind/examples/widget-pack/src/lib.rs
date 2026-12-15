#![forbid(unsafe_code)]
//! A widget pack written as an outside author would write one, to show that the public API of
//! `framebind-core`, `framebind-widgets` and a plugin crate is enough to build widgets and wrap a plugin:
//!
//! - [`strength_meter`]: a custom-drawn four-segment bar for a password's strength.
//! - [`sparkline`]: a small line chart of a series of values.
//! - [`device_badge`]: one line that asks the demo plugin for the device's model and shows it.
//!
//! Each one meets the component contract (`docs/component-contract.md`): theme roles, never
//! raw colours; an accessibility role and label of its own; dark mode, font scale and bold text
//! with no rebuild; nothing allocated per frame at rest. None of them is tappable, so the
//! keyboard and touch-target rules have nothing to check.

mod badge;
mod meter;
mod sparkline;

pub use badge::{DeviceBadge, device_badge};
pub use meter::{MAX_STRENGTH, StrengthMeter, strength_meter};
pub use sparkline::{Sparkline, sparkline};

#[cfg(test)]
mod tests;
