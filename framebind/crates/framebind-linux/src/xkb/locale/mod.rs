//! The locale whose compose table is loaded.

use std::ffi::{CStr, CString, OsString};

/// In the order of C's `setlocale`.
const VARIABLES: [&str; 3] = ["LC_ALL", "LC_CTYPE", "LANG"];

/// For this locale libxkbcommon uses the table of `en_US.UTF-8`.
const NO_LOCALE: &CStr = c"C";

/// A longer name counts as none.
pub(crate) const MAX_LOCALE_BYTES: usize = 128;

/// The first of [`VARIABLES`] that is set and not empty.
pub(crate) fn compose_locale(variable: impl Fn(&str) -> Option<OsString>) -> CString {
    let named = VARIABLES
        .iter()
        .filter_map(|name| variable(name))
        .find(|value| !value.is_empty())
        .filter(|value| value.len() <= MAX_LOCALE_BYTES)
        .and_then(|value| CString::new(value.into_encoded_bytes()).ok());
    named.unwrap_or_else(|| CString::from(NO_LOCALE))
}

#[cfg(test)]
mod tests;
