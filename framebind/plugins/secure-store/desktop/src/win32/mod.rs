//! Windows' own calls, the crate's only `unsafe` code.
//!
//! - [`dpapi`]: the encryption for the signed-in user, the SHA-256, and the folder of the user's
//!   local app data.
//! - [`files`]: the file of a put, renamed and removed through its own handle, for which `std` has
//!   no call.
//!
//! Every pointer given to a call is to bytes that live past it. No call keeps one.

pub(crate) mod dpapi;
pub(crate) mod files;

#[cfg(test)]
mod tests;

/// The code as `GetLastError` gave it.
fn code_of(error: &windows::core::Error) -> u32 {
    crate::blob::codes::of_hresult(error.code().0)
}
