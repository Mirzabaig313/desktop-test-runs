use std::fmt;

use crate::error::PickError;
use crate::limits::{MAX_TYPE_BYTES, MAX_TYPES};

/// What a pick offers the user: the file types the picker shows, or any file.
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct PickOptions {
    types: Vec<String>,
}

impl PickOptions {
    /// Offers any file.
    pub const fn new() -> PickOptions {
        PickOptions { types: Vec::new() }
    }

    /// Offers `types` only, in place of any types set before. An empty list means any file.
    ///
    /// A type is `type/subtype` in lower case. Each part is one or more of the characters `a-z`,
    /// `0-9` and ``! # $ % & ' + - . ^ _ ` | ~`` (RFC 9110's token characters, without upper case
    /// and `*`). A `*` may stand alone as the subtype (`image/*`) or as both parts (`*/*`).
    /// Parameters (`;charset=`) are refused, and so is upper case, as Android matches types
    /// case-sensitively.
    ///
    /// The platform's picker decides what each type shows, and the file the user picks may be of
    /// any type.
    ///
    /// # Errors
    ///
    /// [`PickError::BadType`] for more than [`MAX_TYPES`] types, or a type over [`MAX_TYPE_BYTES`]
    /// or outside the grammar.
    pub fn with_types(self, types: &[&str]) -> Result<PickOptions, PickError> {
        if types.len() > MAX_TYPES || !types.iter().all(|t| is_type_pattern(t)) {
            return Err(PickError::BadType);
        }
        Ok(PickOptions {
            types: types.iter().map(|t| (*t).to_owned()).collect(),
        })
    }

    /// Empty for any file.
    pub(crate) fn types(&self) -> &[String] {
        &self.types
    }
}

/// Shows the number of types, never a type.
impl fmt::Debug for PickOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PickOptions")
            .field("types", &self.types.len())
            .finish()
    }
}

/// Whether `text` fits the grammar of [`PickOptions::with_types`], wildcards included.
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

/// A second `/` is not a type character, so `a/b/c` is refused.
fn is_part(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(is_type_byte)
}

/// RFC 9110's token characters without upper case and `*`.
fn is_type_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"!#$%&'+-.^_`|~".contains(&byte)
}
