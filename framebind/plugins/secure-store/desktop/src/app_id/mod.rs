//! The app's id, which keeps its secrets apart from those of the user's other apps.

use std::error::Error;
use std::fmt;

/// The longest app id, in bytes: the bound of a window's id (`MAX_APP_ID_BYTES` in
/// `framebind-host`).
const MAX_APP_ID_BYTES: usize = 247;

/// Why [`SecureStoreHalf::new`](crate::SecureStoreHalf::new) refused an app id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AppIdError {
    /// It is not at least two parts split by `.`, each of ASCII letters, digits and `_` and
    /// starting with a letter, of 247 bytes at most.
    Invalid,
}

impl fmt::Display for AppIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AppIdError::Invalid => "the app id of the secure store is not valid",
        })
    }
}

impl Error for AppIdError {}

/// An id in lower case, so that two ids which differ in case only are one app on every desktop
/// system: Windows takes no notice of the case of a folder's name.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AppId(String);

impl AppId {
    /// Checks `id` by the rule for a window's id (`WindowIdentity::is_app_id` in `framebind-host`).
    pub(crate) fn new(id: &str) -> Result<AppId, AppIdError> {
        let is_part = |part: &str| {
            let bytes = part.as_bytes();
            let is_taken = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
            bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.iter().all(is_taken)
        };
        if id.len() <= MAX_APP_ID_BYTES && id.contains('.') && id.split('.').all(is_part) {
            Ok(AppId(id.to_ascii_lowercase()))
        } else {
            Err(AppIdError::Invalid)
        }
    }

    #[cfg(any(target_os = "linux", target_os = "windows", test))]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests;
