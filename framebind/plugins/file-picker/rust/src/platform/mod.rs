//! What a platform half written in Rust needs to serve [`CHANNEL`](crate::CHANNEL):
//! [`FilePickerEngine`], the capped read of the picked file ([`ItemReader`]) and the error codes
//! ([`ErrorCode`]). An app does not call these.
//!
//! A half implements [`PickerSource`] and [`PickedItem`] over its platform's calls and forwards
//! every method of `PlatformHalf` to the engine, which starts no thread. The engine reads each
//! request as hostile input, as any crate of an app can write to the channel, and it writes every
//! reply. The Kotlin half implements the same contract on its own.

mod cancel;
mod engine;
mod read;
mod reply;
mod request;

#[cfg(fuzzing)]
pub(crate) use request::decode_request;

pub use crate::wire::{ErrorCode, PICK};
pub use cancel::PickCancel;
pub use engine::{FilePickerEngine, PickedItem, PickerSource, Shown};
pub use read::{ItemReader, READ_CHUNK_BYTES};
pub use reply::PickReply;

#[cfg(test)]
mod tests;
