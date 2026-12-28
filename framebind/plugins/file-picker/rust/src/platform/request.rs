//! Reads a `PICK` request in the layout of `plugins/file-picker/wire-vectors.txt`.
//! `wire::encode_request` writes it.

use framebind_core::plugin::{DecodeError, PluginError, Reader};

use super::ErrorCode;
use crate::limits::MAX_TYPES;
use crate::options::is_type_pattern;
use crate::wire::VERSION;

/// An empty `str`: one length.
const MIN_TYPE_BYTES: usize = 4;

/// The types `payload` offers, borrowed from it. None means any file.
///
/// The count is checked as soon as it is read, so a forged one allocates nothing. The whole layout
/// is read before a type is checked. A type that is not UTF-8 is a type outside the grammar.
///
/// # Errors
///
/// `PluginError::BadMessage` for a message that does not decode: a version other than 1, a message
/// that ends early, a count longer than the bytes left, or a byte after the last type.
/// `ErrorCode::BadType` for more than `MAX_TYPES` types or a type outside the grammar of
/// `PickOptions::with_types`.
pub(crate) fn decode_request(payload: &[u8]) -> Result<Vec<&str>, PluginError> {
    let mut reader = Reader::new(payload);
    if reader.u8().map_err(malformed)? != VERSION {
        return Err(PluginError::BadMessage);
    }
    let count = reader.list_len(MIN_TYPE_BYTES).map_err(malformed)?;
    if usize::try_from(count).map_or(true, |count| count > MAX_TYPES) {
        return Err(ErrorCode::BadType.into());
    }
    let types = (0..count)
        .map(|_| reader.bytes().map_err(malformed))
        .collect::<Result<Vec<&[u8]>, PluginError>>()?;
    reader.finish().map_err(malformed)?;
    types
        .into_iter()
        .map(|bytes| {
            std::str::from_utf8(bytes)
                .ok()
                .filter(|text| is_type_pattern(text))
                .ok_or_else(|| ErrorCode::BadType.into())
        })
        .collect()
}

fn malformed(_: DecodeError) -> PluginError {
    PluginError::BadMessage
}
