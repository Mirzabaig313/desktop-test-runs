//! The file picker plugin for Framebind apps: the user chooses one file in the system's document
//! picker, and the app gets its bytes, its display name and its type. This crate is the Rust half.
//! A platform half answers on the same channel.
//!
//! Make one [`FilePicker`] on the UI thread and call [`FilePicker::pick`] from a worker thread. The
//! call blocks that thread until the user picks a file or closes the picker, the [`CancelToken`] is
//! cancelled, or the host goes away. A pick has no deadline, so give every pick a token and cancel
//! it, for example on sign-out or when the app goes to the background.
//!
//! A file is at most [`MAX_PICKED_FILE_BYTES`] (32 MiB). A larger one is [`PickError::TooLarge`]. A
//! [`PickedFile`] wipes its name, type and bytes when it drops.
//!
//! ```no_run
//! use std::thread;
//!
//! use framebind_core::plugin::CancelToken;
//! use framebind_plugin_file_picker::{FilePicker, PickError, PickOptions};
//!
//! // On the UI thread, inside the runtime: one picker for the app, one token per session.
//! let picker = FilePicker::new();
//! let session = CancelToken::new();
//! let options = PickOptions::new().with_types(&["application/pdf", "image/*"])?;
//!
//! // On a worker thread: the call parks it until the user picks or closes the picker.
//! let token = session.clone();
//! let _worker = thread::spawn(move || -> Result<(), PickError> {
//!     if let Some(file) = picker.pick(&options, &token)? {
//!         let _name: &str = file.name();
//!         let _type: &str = file.mime_type();
//!         let _bytes: &[u8] = file.bytes();
//!     }
//!     Ok(())
//! });
//!
//! // Later, on sign-out or lock, from any thread: a pick still waiting ends with
//! // `PickError::Cancelled`. It sits here only to show the call.
//! session.cancel();
//! # Ok::<(), PickError>(())
//! ```
//!
//! # The platform half
//!
//! On Android the platform half is the Kotlin class `FilePickerPlugin`, which the app's activity
//! lists. Elsewhere it is a half written in Rust over [`platform`], which the app registers with
//! `AppConfig::platform_half`. With none registered, a pick answers [`PickError::Unavailable`] at
//! once.
//!
//! # What leaves the app
//!
//! Nothing. The request carries the types only. The file's bytes, name and type cross from the
//! platform half once, on a sensitive channel, and are never logged.
#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

mod error;
#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzz_entry;
mod limits;
mod options;
mod picked;
pub mod platform;
mod wire;

pub use error::PickError;
pub use limits::{
    MAX_FILE_NAME_BYTES, MAX_MESSAGE_BYTES, MAX_PICKED_FILE_BYTES, MAX_TYPE_BYTES, MAX_TYPES,
};
pub use options::PickOptions;
pub use picked::PickedFile;

use std::fmt;
use std::time::Duration;

use framebind_core::plugin::{BlockingChannel, CancelToken, Channel};

/// The plugin's channel, `framebind.file_picker`, which is sensitive. A platform half declares the
/// same name, `sensitive` flag and message limit.
pub const CHANNEL: Channel =
    Channel::secret("framebind.file_picker").max_message(MAX_MESSAGE_BYTES);

/// Longer than any `Instant` can add, which the blocking call reads as no deadline.
const NO_DEADLINE: Duration = Duration::MAX;

/// The system's file picker. Clones reach the same plugin.
#[derive(Clone)]
pub struct FilePicker {
    channel: BlockingChannel,
}

impl FilePicker {
    /// Creates a picker. Call it on the UI thread.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
    #[expect(
        clippy::new_without_default,
        reason = "a `Default` would panic outside the runtime wherever a default is built"
    )]
    pub fn new() -> FilePicker {
        FilePicker {
            channel: CHANNEL.blocking(),
        }
    }

    /// Shows the system's picker with `options` and returns the file the user picked, or `None`
    /// when the user closed the picker. Call it on any thread but the UI thread.
    ///
    /// It blocks with no deadline: until the reply, until `cancel` is cancelled, or until the host
    /// goes away. A cancel ends the call at once and tells the platform half to stop. A picker
    /// already on screen stays there until the user leaves it, as on Android, unless the half can
    /// close it.
    ///
    /// The platform half runs one pick at a time. It stays busy while a cancelled picker is still
    /// on screen, and while a file provider stalls in a read that the half cannot end.
    ///
    /// # Errors
    ///
    /// Any [`PickError`]. A second pick while one runs is [`PickError::Busy`], and with no platform
    /// half registered every pick is [`PickError::Unavailable`].
    ///
    /// # Panics
    ///
    /// In debug builds, when called on the UI thread.
    pub fn pick(
        &self,
        options: &PickOptions,
        cancel: &CancelToken,
    ) -> Result<Option<PickedFile>, PickError> {
        let request = wire::encode_request(options);
        let reply = self
            .channel
            .call_with(wire::PICK, request, NO_DEADLINE, cancel)
            .map_err(PickError::from_plugin)?;
        wire::decode_reply(reply, MAX_PICKED_FILE_BYTES)
    }
}

impl fmt::Debug for FilePicker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilePicker")
            .field("channel", &CHANNEL.name())
            .finish()
    }
}

#[cfg(test)]
mod tests;
