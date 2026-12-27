//! The file picker plugin's Rust half: the user chooses one file in the system's document picker,
//! and the app gets its bytes, its display name and its type. A platform half answers on the same
//! channel.
//!
//! An app makes one [`FilePicker`] on the UI thread, inside the runtime, and calls
//! [`FilePicker::pick`] from a worker thread with a [`CancelToken`]. The call parks the worker
//! until the user picks a file or closes the picker, the token is cancelled, or the host goes
//! away; a pick has no deadline, because the user may take any time. [`PickOptions`] names the
//! types the picker offers, checked before anything is sent.
//!
//! The platform half reads the whole file into one message, so a file is at most
//! [`MAX_PICKED_FILE_BYTES`] (32 MiB); a larger one is [`PickError::TooLarge`]. Its reply is
//! hostile input: it is read strictly, and a reply that does not decode is refused whole and
//! wiped. A [`PickedFile`] wipes its name, type and bytes when it drops.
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
//! # Where no half is registered
//!
//! On Android the platform half is the Kotlin class `FilePickerPlugin`, which the app's activity
//! lists. On any other platform it is a half written in Rust over [`platform`], which the app
//! registers with `AppConfig::platform_half`. With none registered, each host answers this way:
//!
//! - The Android host answers a call with `PluginError::Missing`, and so does a test with no fake
//!   platform half: a pick answers [`PickError::Unavailable`] at once.
//! - The Apple, Windows and Linux hosts queue the call with nothing to answer it: a pick waits
//!   until its token is cancelled or the host goes away.
//!
//! An app gives every pick a token it cancels, for example on sign-out or when the app goes to
//! the background.
//!
//! # What leaves the app
//!
//! Nothing: the request carries the types only. The file's bytes, name and type cross from the
//! platform half once, on a sensitive channel, and the Rust half never logs them; `Debug` prints
//! lengths. The wire format is in `plugins/file-picker/wire-vectors.txt`, which this crate's
//! tests read.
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

/// The plugin's channel: `framebind.file_picker`, sensitive, with [`MAX_MESSAGE_BYTES`] as its
/// limit; every platform half declares the same three (on Android `FilePickerPlugin`).
pub const CHANNEL: Channel =
    Channel::secret("framebind.file_picker").max_message(MAX_MESSAGE_BYTES);

/// The wait of a pick: longer than any `Instant` can add, which the blocking call reads as no
/// deadline, so only a reply, the token or the host's close ends it.
const NO_DEADLINE: Duration = Duration::MAX;

/// The picker: a blocking channel to the plugin.
///
/// `Clone`, `Send` and `Sync`: a clone reaches the same plugin.
#[derive(Clone)]
pub struct FilePicker {
    channel: BlockingChannel,
}

impl FilePicker {
    /// UI thread, inside the runtime: makes the blocking channel.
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

    /// Any thread but the UI thread: shows the system's picker with `options` and returns the
    /// file the user picked, or `None` when the user closed the picker.
    ///
    /// It waits with no deadline: until the reply, until `cancel` is cancelled (the platform
    /// half is then told to stop; a picker already on screen stays there until the user leaves
    /// it, as on Android, unless the half can close it), or until the host goes away. The
    /// platform half runs one pick at a time and answers a second [`PickError::Busy`]. On
    /// Android a provider that stalls keeps the platform half busy until its read ends:
    /// cancelling the token closes the file to end a stalled read, and asks the provider to stop
    /// opening it, which a provider may ignore.
    ///
    /// With no half registered the Apple, Windows and Linux hosts queue the call with nothing to
    /// answer it, so a pick there waits until `cancel` is cancelled: an app gives the pick a
    /// token it cancels, for example on sign-out or when the app goes to the background. The
    /// Android host answers such a channel `PluginError::Missing`, which is
    /// [`PickError::Unavailable`] at once.
    ///
    /// # Errors
    ///
    /// The [`PickError`] the channel or the platform half answers, as its variants' docs say:
    /// `TooLarge` for a file over [`MAX_PICKED_FILE_BYTES`], `Unreadable` for a file that could
    /// not be read or a reply that does not decode (wiped), `Busy`, `Cancelled`, `Closed` once
    /// the host is gone, `Unavailable` with no platform half registered.
    ///
    /// # Panics
    ///
    /// In debug builds, when called on the UI thread, which never waits on another thread
    /// (`BlockingChannel::call_with` asserts it).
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

/// The channel's name; the picker holds nothing else.
impl fmt::Debug for FilePicker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilePicker")
            .field("channel", &CHANNEL.name())
            .finish()
    }
}

#[cfg(test)]
mod tests;
