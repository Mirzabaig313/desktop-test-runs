//! The messages between this crate and a platform half, in the layouts of
//! `plugins/file-picker/wire-vectors.txt`: the request this crate writes, here, and the reply it
//! reads, in `decode`, with the error codes a platform half answers in place of a reply.

use framebind_core::plugin::Writer;

use crate::options::PickOptions;

mod decode;

#[cfg(any(fuzzing, test))]
pub(crate) use decode::decode_bytes;
pub(crate) use decode::decode_reply;

/// The one method of the channel: show the picker and answer with the reply. A platform half
/// answers any other method as unknown. Kotlin twin `FilePickerPlugin.PICK`.
pub(crate) const PICK: u32 = 0;

/// The version byte that starts every message; a message of another version is refused.
pub(crate) const VERSION: u8 = 1;

/// The error codes a platform half answers a `PICK` with in place of a reply, the same for every
/// half and listed in `plugins/file-picker/wire-vectors.txt`. `PickError` reads each as the
/// variant its doc names; the bridge's own code, -1, and any other code are
/// `PickError::Unreadable`. Kotlin twin `FilePickerErrorCode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorCode {
    /// Code 1: the file is over `MAX_PICKED_FILE_BYTES`. `PickError::TooLarge`.
    TooLarge,
    /// Code 2: the file could not be opened or read. `PickError::Unreadable`.
    Unreadable,
    /// Code 3: the request holds a type outside the grammar or its limits.
    /// `PickError::BadType`.
    BadType,
    /// Code 4: a pick of this half is already running. `PickError::Busy`.
    Busy,
    /// Code 5: the call was cancelled while the file was read. `PickError::Cancelled`.
    Cancelled,
}

impl ErrorCode {
    /// The code numbered `code`, or `None` for a number outside 1 to 5.
    pub(crate) fn from_code(code: i32) -> Option<ErrorCode> {
        Some(match code {
            1 => ErrorCode::TooLarge,
            2 => ErrorCode::Unreadable,
            3 => ErrorCode::BadType,
            4 => ErrorCode::Busy,
            5 => ErrorCode::Cancelled,
            _ => return None,
        })
    }
}

/// The request of a `PICK`: the version and the types, in order. The types are the app's own
/// choice, not the user's data, so the writer is a plain one; the call still goes on the
/// sensitive channel.
pub(crate) fn encode_request(options: &PickOptions) -> Vec<u8> {
    let types = options.types();
    let count = u32::try_from(types.len()).expect("at most MAX_TYPES, checked by with_types");
    let mut w = Writer::new();
    w.u8(VERSION).list_len(count);
    for file_type in types {
        w.str(file_type);
    }
    w.finish()
}
