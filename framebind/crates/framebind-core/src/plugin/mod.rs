//! The plugin channel between Rust and native platform code.
//!
//! A [`Channel`] is a name with calls (Rust sends a method and a payload, and later gets one
//! reply), events (the native side sends them while Rust listens), and cancel. Its core, the
//! [`PluginBridge`], is thread-safe, with two front ends: callbacks and signals on the UI thread
//! ([`Channel::call`], [`Channel::listen`]), and a blocking handle for other threads
//! ([`BlockingChannel`]). The other end is a [`NativeSide`]: the Android host forwards to
//! Kotlin, and tests use [`testing::TestNative`]. A plugin's platform half may also be written
//! in Rust ([`PlatformHalf`]), which a host runs on threads of its own. A plugin whose
//! capability needs a runtime permission reports its state as a [`PermissionState`]. A plugin that
//! hands text to the system checks it with [`check_outside_text`] and takes a [`LockScreen`].
//!
//! A payload is never logged: `Debug` shows the channel, the method and the length only. On a
//! sensitive channel every buffer the channel held is wiped once it is delivered or dropped.
//!
//! [`codec`] is the binary message format both sides speak; its wire layout is fixed in the
//! shared vectors file `plugins/codec-vectors.txt`, which the Kotlin twin is tested against.

mod blocking;
mod bridge;
mod channel;
pub mod codec;
mod half;
mod outside_text;
mod payload;
mod permission;
pub mod testing;

pub use blocking::{BlockingChannel, CancelToken};
pub use bridge::{
    MAX_HELD_CALLS, MAX_PENDING_CALLS, MAX_PENDING_EVENTS, NativeSide, Outgoing, PluginBridge,
    PluginError,
};
pub use channel::{CallHandle, Channel, ListenHandle};
pub(crate) use channel::{Delivered, PluginUi, plugin_ui};
pub use codec::{DecodeError, Reader, Writer};
pub use half::{
    HALF_FAILED_CODE, HalfAnswer, HalfCall, HalfEmitter, HalfEvents, HalfReply, MAX_HALF_THREADS,
    PlatformHalf,
};
pub use outside_text::{LockScreen, OutsideTextError, check_outside_text, shows_something};
pub use payload::Payload;
pub use permission::PermissionState;
pub use testing::TestNative;
/// The wrapper that wipes the bytes [`Payload::into_vec`] and [`HalfCall::take_payload`] return,
/// named here so a plugin crate needs no dependency on `zeroize`.
pub use zeroize::Zeroizing;

#[cfg(test)]
mod tests;
