//! What a platform half written in Rust needs to serve the channel: its decisions,
//! [`LiveUpdateEngine`], over the platform's live statuses as a [`LiveSurface`], what a surface is
//! given ([`PostedContent`], [`LatePost`], [`OnAccess`]) and answers ([`ShowReply`],
//! [`Removal`]), and the
//! channel's method numbers ([`SHOW`], [`END`], [`END_ALL`] and the rest). An app does not call
//! these: it starts a live update with [`start`](crate::start), and these are for the half on the
//! other side of [`CHANNEL`](crate::CHANNEL).
//!
//! A half implements [`LiveSurface`] over its platform's calls and hands every method of
//! `PlatformHalf` on to the engine, which implements that trait itself. The engine reads each
//! request as hostile input, since any crate of an app can write to the channel, and it writes
//! every reply: a surface never sees the wire.
//!
//! **What stays on screen.** [`end_all`](crate::end_all) is what an app calls at lock and at
//! sign-out, so nothing may outlive it, and no further call may be needed. The engine runs one call
//! at a time, in arrival order. It owes a removal for each end, for a first show that fails, for a
//! post that lands after its live update ended, and for a live update that the system ended or that
//! had no show for its `stale_after_ms`. A removal the surface could not make is made again after a
//! wait that grows, for as long as the app runs. The close tries once, also
//! beside a removal that hangs, and for an end that still waited in the host's queue; what is left
//! then, and what an earlier run of the app left, is removed at the first call of the next run.
//!
//! Its Kotlin twin is the Android half, `LiveUpdatePlugin`, which implements the same contract on
//! its own; `plugins/live-update/wire-vectors.txt` holds both to one wire.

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
