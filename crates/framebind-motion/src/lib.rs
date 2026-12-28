//! Motion helpers built on the animations of `framebind-core`:
//!
//! - [`animated_show`] fades a child in and out and animates its height.
//! - [`cross_fade`] fades from one keyed child to the next.
//! - [`animated_size`] animates a box to its child's new size.
//!
//! The default motions are those of Jetpack Compose. The helpers ask for frames only while they
//! move. With [`Env::reduce_motion`](framebind_core::Env::reduce_motion) every change is immediate.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

mod cross_fade;
mod progress;
mod show;
mod size;

pub use cross_fade::{CrossFade, MAX_CROSS_FADE_CHILDREN, cross_fade};
pub use show::{AnimatedShow, animated_show};
pub use size::{AnimatedSize, animated_size};

/// Length of a tween in ms when `duration_ms` is not set. Compose's default.
pub const DEFAULT_MOTION_MS: u32 = 300;

#[cfg(test)]
mod tests;
