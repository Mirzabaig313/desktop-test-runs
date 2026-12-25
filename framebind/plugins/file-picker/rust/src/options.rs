//! `PickOptions`: the types a pick offers, and the one grammar of a type, which the reply
//! decoder applies to a reply's type too.

use std::fmt;

use crate::error::PickError;
use crate::limits::{MAX_TYPE_BYTES, MAX_TYPES};

/// What a pick offers the user: the file types the picker shows, or any file.
///
/// `Clone`, `Send` and `Sync`. Its `Debug` prints the number of types.
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct PickOptions {
    types: Vec<String>,
}

impl PickOptions {
    /// Any file.
    pub const fn new() -> PickOptions {
        PickOptions { types: Vec::new() }
    }

    /// These options offering `types` only, in this order, in place of any types they held; no
    /// type means any file.
    ///
    /// A type is `type/subtype` in lower case: each part one or more of the characters `a-z`,
    /// `0-9` and ``! # $ % & ' + - . ^ _ ` | ~`` (RFC 9110's token characters, without upper case
    /// and `*`), or `*` alone as the subtype (`image/*`) or as both parts (`*/*`); no
    /// parameters (`;charset=`). Lower case only, because Android matches types case-sensitively
    /// (the note on `Intent.setType`). The platform's picker decides what each type shows; the
    /// file the user picks may be of any type.
    ///
    /// # Errors
    ///
    /// `PickError::BadType` for more than `MAX_TYPES` types, or a type over `MAX_TYPE_BYTES` or
    /// outside the grammar; the options are dropped.
    pub fn with_types(self, types: &[&str]) -> Result<PickOptions, PickError> {
        if types.len() > MAX_TYPES || !types.iter().all(|t| is_type_pattern(t)) {
            return Err(PickError::BadType);
        }
        Ok(PickOptions {
            types: types.iter().map(|t| (*t).to_owned()).collect(),
        })
    }

    /// The types, in order; empty for any file.
    pub(crate) fn types(&self) -> &[String] {
        &self.types
    }
}

/// The number of types; never a type.
impl fmt::Debug for PickOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PickOptions")
            .field("types", &self.types.len())
            .finish()
    }
}

/// Whether `text` is a type a request may offer: the grammar of `PickOptions::with_types`,
/// wildcards included, of at most `MAX_TYPE_BYTES`.
pub(crate) fn is_type_pattern(text: &str) -> bool {
    if text.len() > MAX_TYPE_BYTES {
        return false;
    }
    let Some((main, sub)) = text.split_once('/') else {
        return false;
    };
    match (main, sub) {
        ("*", "*") => true,
        ("*", _) => false,
        (_, "*") => is_part(main),
        _ => is_part(main) && is_part(sub),
    }
}

/// Whether `text` is the type of a picked file: a type pattern with no wildcard.
pub(crate) fn is_file_type(text: &str) -> bool {
    !text.contains('*') && is_type_pattern(text)
}

/// One or more type characters; a second `/` is not one, so `a/b/c` is refused.
fn is_part(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(is_type_byte)
}

/// RFC 9110's token characters without upper case and `*`.
fn is_type_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"!#$%&'+-.^_`|~".contains(&byte)
}
