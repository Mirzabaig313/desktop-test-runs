//! What a platform half written in Rust needs to serve the channel. An app does not use it.
//!
//! A half implements [`LiveSurface`] over its platform's calls and hands every method of
//! `PlatformHalf` on to a [`LiveUpdateEngine`]. The engine reads each request as hostile input,
//! since any crate of an app can write to the channel, and writes every reply: a surface never sees
//! the wire.
//!
//! **What stays on screen.** Nothing may outlive an [`end_all`](crate::end_all), and the app must
//! not have to call again. The engine runs one call at a time, in arrival order. It owes a removal
//! for each end, for a first show that fails, for a post that lands after its live update ended,
//! and for a live update that the system ended or that had no show for its `stale_after_ms`. A
//! removal the surface could not make is repeated after a wait that grows, for as long as the app
//! runs. The close tries once, also beside a removal that hangs, and for an end that still waited
//! in the host's queue. What is left then, and what an earlier run of the app left, is removed at
//! the first call of the next run.

mod content;
pub(crate) mod decode;
mod engine;
#[cfg(test)]
mod fake_clock;
mod pace;
pub(crate) mod reply;
mod shared;
mod surface;

pub use crate::wire::{
    ACCESS, END, END_ALL, OPEN_PROMOTION_SETTINGS, Outcome, REQUEST_NOTIFICATIONS,
    SET_CHANNEL_NAME, SHOW, ShowReply,
};
pub use content::{PostedContent, PostedLockScreen};
pub use engine::LiveUpdateEngine;
pub use shared::MAX_CLOSE_REMOVAL_MS;
pub use surface::{LatePost, LiveSurface, OnAccess, Removal};

#[cfg(test)]
pub(crate) mod tests;
