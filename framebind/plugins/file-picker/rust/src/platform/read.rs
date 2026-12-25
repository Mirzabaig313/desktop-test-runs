//! The capped read of a picked file, straight into the reply's own buffer.

use std::fmt;
use std::io::{ErrorKind, Read};

use framebind_core::plugin::{HalfCall, PluginError};

use super::reply::ReplyWriter;
use super::{ErrorCode, PickCancel, PickReply};
use crate::limits::MAX_PICKED_FILE_BYTES;

/// The most bytes one step of a read asks its source for, 64 KiB; a cancel is seen between two
/// steps.
pub const READ_CHUNK_BYTES: usize = 64 * 1024;

/// The cap as a reported size is given, so no size is cut before it is compared.
const MAX_REPORTED_BYTES: u64 = MAX_PICKED_FILE_BYTES as u64;

/// Reads one pick's file into its reply. [`FilePickerEngine`](super::FilePickerEngine) makes it
/// and hands it to [`PickedItem::read`](super::PickedItem::read).
///
/// Kotlin twin `PickReply.readData`.
pub struct ItemReader<'a> {
    cancel: &'a PickCancel,
    /// The pick's call, whose flag the host sets before it queues the half's `cancel`.
    call: &'a HalfCall,
}

impl<'a> ItemReader<'a> {
    pub(crate) fn new(cancel: &'a PickCancel, call: &'a HalfCall) -> ItemReader<'a> {
        ItemReader { cancel, call }
    }

    /// `ErrorCode::Cancelled` once the pick is cancelled. The host's flag counts too: the half's
    /// `cancel` may still wait behind another half's hook.
    pub(crate) fn check_wanted(&self) -> Result<(), ErrorCode> {
        if self.cancel.is_cancelled() || self.call.is_cancelled() {
            return Err(ErrorCode::Cancelled);
        }
        Ok(())
    }

    /// Reads `bytes` to its end, on the calling thread, into the reply of a file with this name
    /// and type.
    ///
    /// - `name` is the file's display name as the platform gives it, empty for none. It is cut
    ///   to [`MAX_FILE_NAME_BYTES`](crate::MAX_FILE_NAME_BYTES) at a character boundary.
    /// - `mime_type` is the platform's type, `None` for none. It is lower-cased in ASCII, and
    ///   `application/octet-stream` takes the place of none and of one outside the grammar of
    ///   [`PickOptions::with_types`](crate::PickOptions::with_types), or with a `*`.
    /// - `size_hint` is the size of what `bytes` gives, as the platform reports it, `None` when it
    ///   reports none. One over [`MAX_PICKED_FILE_BYTES`](crate::MAX_PICKED_FILE_BYTES) refuses
    ///   the file before any read, so the size is taken as close to the read as the platform
    ///   allows. Any other only sets the buffer's first capacity: a wrong one costs a copy or
    ///   room, never a byte. This never asks for the size itself.
    ///
    /// Each step asks `bytes` for at most [`READ_CHUNK_BYTES`], right into the reply's buffer,
    /// so no second copy of the file is made; a buffer that is outgrown is wiped. An interrupted
    /// step is tried again. The caller's `name` and `mime_type` are the caller's to wipe.
    ///
    /// # Errors
    ///
    /// Everything read is wiped, and the item hands the error on as its own:
    /// [`ErrorCode::TooLarge`] for a `size_hint` over the cap and at the first byte past it,
    /// whatever the hint said, [`ErrorCode::Cancelled`] when the pick is cancelled before a step,
    /// and [`ErrorCode::Unreadable`] for any other failure of `bytes`, whose own text goes nowhere.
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
