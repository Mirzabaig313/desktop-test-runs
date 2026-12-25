//! What a platform half written in Rust needs to serve the channel: its decisions,
//! [`FilePickerEngine`], over the platform's picker as a [`PickerSource`], the capped read of the
//! picked file ([`ItemReader`]), the error codes a half answers in place of a reply
//! ([`ErrorCode`]) and the channel's one method ([`PICK`]). An app does not call these: it picks
//! with [`FilePicker::pick`](crate::FilePicker::pick), and these are for the half on the other
//! side of [`CHANNEL`](crate::CHANNEL).
//!
//! A half implements [`PickerSource`] and [`PickedItem`] over its platform's calls and hands
//! every method of `PlatformHalf` on to the engine, which implements that trait itself. The
//! engine reads each request as hostile input, since any crate of an app can write to the
//! channel, and it writes every reply: a source never sees the wire. The engine starts no
//! thread. Its Kotlin twin is the Android half, `FilePickerPlugin` over its own `DocumentSource`,
//! which implements the same contract on its own; `plugins/file-picker/wire-vectors.txt` holds
//! both to one wire.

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
