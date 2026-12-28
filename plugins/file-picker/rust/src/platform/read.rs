use std::fmt;
use std::io::{ErrorKind, Read};

use framebind_core::plugin::{HalfCall, PluginError};

use super::reply::ReplyWriter;
use super::{ErrorCode, PickCancel, PickReply};
use crate::limits::MAX_PICKED_FILE_BYTES;

/// The most bytes one step of a read asks its source for, 64 KiB. A cancel is seen between two
/// steps.
pub const READ_CHUNK_BYTES: usize = 64 * 1024;

/// A `u64`, so that no reported size is cut before it is compared.
const MAX_REPORTED_BYTES: u64 = MAX_PICKED_FILE_BYTES as u64;

/// Reads one pick's file into its reply. [`FilePickerEngine`](super::FilePickerEngine) hands it to
/// [`PickedItem::read`](super::PickedItem::read).
pub struct ItemReader<'a> {
    cancel: &'a PickCancel,
    /// The host sets its flag before it queues the half's `cancel`.
    call: &'a HalfCall,
}

impl<'a> ItemReader<'a> {
    pub(crate) fn new(cancel: &'a PickCancel, call: &'a HalfCall) -> ItemReader<'a> {
        ItemReader { cancel, call }
    }

    /// `ErrorCode::Cancelled` once the pick is cancelled. The call's flag counts too, as the half's
    /// `cancel` may still wait behind another half's hook.
    pub(crate) fn check_wanted(&self) -> Result<(), ErrorCode> {
        if self.cancel.is_cancelled() || self.call.is_cancelled() {
            return Err(ErrorCode::Cancelled);
        }
        Ok(())
    }

    /// Reads `bytes` to its end, on the calling thread, into the reply of a file with this name and
    /// type.
    ///
    /// - `name` is the file's display name, empty for none. It is cut to
    ///   [`MAX_FILE_NAME_BYTES`](crate::MAX_FILE_NAME_BYTES) at a character boundary.
    /// - `mime_type` is the platform's type. It is lower-cased in ASCII. `application/octet-stream`
    ///   takes the place of `None` and of a type outside the grammar of
    ///   [`PickOptions::with_types`](crate::PickOptions::with_types), or with a `*`.
    /// - `size_hint` is the size the platform reports. One over
    ///   [`MAX_PICKED_FILE_BYTES`](crate::MAX_PICKED_FILE_BYTES) refuses the file before any read.
    ///   Any other only sets the buffer's first capacity, so a wrong one is harmless.
    ///
    /// The bytes go straight into the reply's buffer, at most [`READ_CHUNK_BYTES`] at a time, and
    /// an outgrown buffer is wiped. The caller wipes its own `name` and `mime_type`.
    ///
    /// # Errors
    ///
    /// Everything read is wiped. The item returns the error as its own: [`ErrorCode::TooLarge`] for
    /// a `size_hint` over the cap and at the first byte past it, whatever the hint said,
    /// [`ErrorCode::Cancelled`] when the pick is cancelled before a step, and
    /// [`ErrorCode::Unreadable`] for any other failure of `bytes`.
    pub fn read(
        &self,
        name: &str,
        mime_type: Option<&str>,
        size_hint: Option<u64>,
        bytes: &mut dyn Read,
    ) -> Result<PickReply, PluginError> {
        if size_hint.is_some_and(|size| size > MAX_REPORTED_BYTES) {
            return Err(ErrorCode::TooLarge.into());
        }
        let mut writer = ReplyWriter::new(name, mime_type, size_hint, MAX_PICKED_FILE_BYTES);
        self.read_to_end(&mut writer, bytes)?;
        Ok(writer.finish())
    }

    fn read_to_end(&self, writer: &mut ReplyWriter, bytes: &mut dyn Read) -> Result<(), ErrorCode> {
        loop {
            self.check_wanted()?;
            match bytes.read(writer.room()) {
                Ok(0) => return Ok(()),
                Ok(read) => writer.advance(read)?,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Err(ErrorCode::Unreadable),
            }
        }
    }
}

impl fmt::Debug for ItemReader<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ItemReader")
            .field("cancel", self.cancel)
            .finish()
    }
}
