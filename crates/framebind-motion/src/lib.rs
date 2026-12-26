//! Motion helpers built on `framebind-core`'s animation: [`animated_show`], which fades a child
//! in and out and grows and shrinks its height, [`cross_fade`], which fades from one keyed child
//! to the next, and [`animated_size`], which moves a box to its child's new size. The crate uses
//! core only, not `framebind-widgets`.
//!
//! The defaults are Compose's: a show and hide and a size run the spring of `fadeIn`,
//! `expandIn` and `animateContentSize`, and a cross-fade runs `tween()`, 300 ms along
//! [`Easing::FastOutSlowIn`](framebind_core::Easing). Each helper asks for frames only while it
//! moves, and with [`Env::reduce_motion`](framebind_core::Env::reduce_motion) it changes at
//! once.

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

/// Compose's default length for a `tween()`, in ms: how long a [`cross_fade`] takes unless its
/// `duration_ms` says otherwise, and how long an [`animated_show`] or an [`animated_size`] takes
/// once its `easing` makes it a tween and `duration_ms` is not set.
pub const DEFAULT_MOTION_MS: u32 = 300;

#[cfg(test)]
mod tests;
