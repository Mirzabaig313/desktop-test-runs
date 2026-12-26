//! The locale whose compose table the host loads.

use std::ffi::{CStr, CString, OsString};

/// The variables that name the locale of typed text, in the order C's `setlocale` reads them.
const VARIABLES: [&str; 3] = ["LC_ALL", "LC_CTYPE", "LANG"];

/// The locale of a process with none; libxkbcommon reads the table of `en_US.UTF-8` for it.
const NO_LOCALE: &CStr = c"C";

/// The longest locale name read, in bytes; a longer one counts as none.
pub(crate) const MAX_LOCALE_BYTES: usize = 128;

/// The user's locale, from the environment `variable` reads: the first of [`VARIABLES`] that is
/// set and not empty.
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
