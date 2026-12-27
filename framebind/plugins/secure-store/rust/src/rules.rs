//! What a name and a secret may be. The app's side checks both before it sends anything, and a
//! platform half checks them again, since any crate of an app can write to the channel.

use crate::limits::{MAX_NAME_BYTES, MAX_SECRET_BYTES};
use crate::wire::ErrorCode;

/// A name is 1 to `MAX_NAME_BYTES` bytes of `a` to `z`, `0` to `9`, `.`, `_` and `-`, and does not
/// start with a dot. So no name is a path or a hidden file. It is still no file name: on Windows
/// `a.` is the file `a`, and `nul` is a device.
pub(crate) fn check_name(name: &str) -> Result<(), ErrorCode> {
    let is_good = (1..=MAX_NAME_BYTES).contains(&name.len())
        && !name.starts_with('.')
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
        });
    if is_good {
        Ok(())
    } else {
        Err(ErrorCode::BadName)
    }
}

/// A secret has 1 to `MAX_SECRET_BYTES` bytes.
pub(crate) fn check_secret_size(len: usize) -> Result<(), ErrorCode> {
    match len {
        0 => Err(ErrorCode::Empty),
        1..=MAX_SECRET_BYTES => Ok(()),
        _ => Err(ErrorCode::TooLarge),
    }
}
