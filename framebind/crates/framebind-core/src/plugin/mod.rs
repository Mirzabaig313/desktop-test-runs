//! Plugin channels between Rust and native platform code.
//!
//! On a [`Channel`], Rust makes calls that get one reply each, and the native side sends events
//! while Rust listens. Use callbacks and signals on the UI thread ([`Channel::call`],
//! [`Channel::listen`]) and a [`BlockingChannel`] on other threads. The other end is a
//! [`NativeSide`]: the Android host forwards to Kotlin, and tests use [`testing::TestNative`]. A
//! plugin's platform half can also be written in Rust ([`PlatformHalf`]).
//!
//! A plugin reports the state of a runtime permission as a [`PermissionState`]. One that hands text
//! to the system checks it with [`check_outside_text`] and takes a [`LockScreen`].
//!
//! Payloads are never logged. On a channel made with [`Channel::secret`] they are also wiped after
//! use.
//!
//! [`codec`] is the message format. `plugins/codec-vectors.txt` has the test vectors that the Rust
//! and the Kotlin side share.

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
/// The wrapper that wipes the bytes from [`Payload::into_vec`] and [`HalfCall::take_payload`].
pub use zeroize::Zeroizing;

#[cfg(test)]
mod tests;
