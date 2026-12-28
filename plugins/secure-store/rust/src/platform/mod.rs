//! What a platform half written in Rust needs to serve the channel. An app does not use it.
//!
//! A half implements [`SecretKeeper`] over its system's calls and hands every method of
//! `PlatformHalf` on to a [`SecureStoreEngine`]. The engine reads each request as hostile input,
//! since any crate of an app can write to the channel, and writes every reply: a keeper never sees
//! a message.
//!
//! # The order of the checks
//!
//! The first check that fails decides. The Android half has no engine and keeps the same order.
//!
//! 1. The message decodes whole, else `PluginError::BadMessage`. Then the call waits its turn, or
//!    is [`ErrorCode::Busy`] at once behind a call that nobody waits for any more.
//! 2. The switches are known, else [`ErrorCode::TooWeak`]. `SECURITY` answers for the switches it
//!    knows.
//! 3. The name: [`ErrorCode::BadName`].
//! 4. The secret's size: [`ErrorCode::Empty`] and [`ErrorCode::TooLarge`].
//! 5. `app_only`: [`ErrorCode::TooWeak`] unless [`SecretKeeper::readers`] is `ThisApp`, or the
//!    build is one for the simulator of an Apple system.
//! 6. `in_hardware`: [`ErrorCode::NoHardware`] unless [`SecretKeeper::has_hardware`].
//! 7. A put: a secret of an unknown version stays, [`ErrorCode::UnknownVersion`]; a new name past
//!    [`MAX_SECRETS`](crate::MAX_SECRETS) is [`ErrorCode::Full`]. An `unlock`: a second one is
//!    [`ErrorCode::Busy`].
//! 8. The keeper's own answer. What a get found is compared once more with what the store asks for.
//!
//! A get that finds nothing asks [`SecretKeeper::look`] too, and is [`ErrorCode::Unavailable`] when
//! that finds a secret. `DELETE` and `CLEAR` do not check the strength, so they work in every
//! store.

mod cancel;
mod engine;
mod keeper;
pub(crate) mod reply;
pub(crate) mod request;
mod shared;
pub mod testing;
mod turns;

pub use crate::limits::{MAX_UNLOCK_THREADS, MAX_WORK_THREADS};
pub use crate::security::{KeyHolder, Readers};
pub use crate::strength::Strength;
pub use crate::wire::{CLEAR, DELETE, ErrorCode, GET, PUT, SECURITY, UNLOCK};
pub use cancel::UnlockCancel;
pub use engine::SecureStoreEngine;
#[cfg(debug_assertions)]
pub(crate) use engine::{answer, check_strength};
pub use keeper::{FoundSecret, Hardware, Kept, KeptIn, SecretKeeper};

#[cfg(test)]
pub(crate) mod tests;
