//! What a platform half written in Rust needs to serve the channel: its decisions,
//! [`SecureStoreEngine`], over the system's store as a [`SecretKeeper`]; what a keeper is given
//! ([`Strength`], [`Secret`](crate::Secret), [`UnlockCancel`]) and answers ([`FoundSecret`],
//! [`Kept`], [`Hardware`], [`KeyHolder`], [`ErrorCode`]); and the channel's method
//! numbers ([`PUT`] and the rest). An app does not use these: they are for the half on the other
//! side of [`CHANNEL`](crate::CHANNEL).
//!
//! A half implements [`SecretKeeper`] over its system's calls and hands every method of
//! `PlatformHalf` on to the engine, which implements that trait itself. The engine reads each
//! request as hostile input, since any crate of an app can write to the channel, and writes every
//! reply: a keeper never sees a message.
//!
//! # The order of the checks
//!
//! The first that fits decides, and the Android half, which is written in Kotlin and has no engine,
//! keeps the same order. `plugins/secure-store/wire-vectors.txt` holds both to one wire.
//!
//! 1. The message decodes whole, else `PluginError::BadMessage`. Behind a call that still runs in
//!    the system and that nobody waits for any more the answer is then [`ErrorCode::Busy`], at
//!    once. Behind one that somebody waits for, a call waits its turn.
//! 2. The switches are known, else [`ErrorCode::TooWeak`]: a half cannot promise what it does not
//!    know. `SECURITY` promises nothing and answers for the switches it knows.
//! 3. The name, [`ErrorCode::BadName`].
//! 4. The secret's size, [`ErrorCode::Empty`] and [`ErrorCode::TooLarge`].
//! 5. `app_only`: [`ErrorCode::TooWeak`] unless [`SecretKeeper::readers`] is `ThisApp`,
//!    or the build is one for the simulator of an Apple system.
//! 6. `in_hardware`: [`ErrorCode::NoHardware`] unless [`SecretKeeper::has_hardware`].
//! 7. A put: a secret of an unknown version stays, [`ErrorCode::UnknownVersion`]; a new name past
//!    [`MAX_SECRETS`](crate::MAX_SECRETS) is [`ErrorCode::Full`]. An `unlock`: a second one is
//!    [`ErrorCode::Busy`].
//! 8. The keeper's own answer. What a get found is compared with what the store asks for once more.
//!
//! A get that finds none asks [`SecretKeeper::look`] too, and is [`ErrorCode::Unavailable`] when
//! that finds a secret. `DELETE` and `CLEAR` have no step about the strength, so they work in every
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
pub use keeper::{FoundSecret, Hardware, Kept, KeptIn, SecretKeeper};

#[cfg(test)]
pub(crate) mod tests;
