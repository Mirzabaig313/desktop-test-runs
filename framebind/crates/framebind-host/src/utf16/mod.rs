//! Strict UTF-16 decoding of text from a platform shell.

use framebind_core::DEFAULT_MAX_LEN_BYTES;

/// The longest string a platform shell may pass, in UTF-16 units: 1 MiB. A longer one is refused,
/// not cut. Android's `Clipboard.MAX_PASTE_UNITS` must match.
pub const MAX_TEXT_UNITS: usize = DEFAULT_MAX_LEN_BYTES / 2;

/// Decodes `units`. `None` if there are more than [`MAX_TEXT_UNITS`] or a surrogate is unpaired:
/// replacing it by U+FFFD could silently change a password.
///
/// The string is allocated once at its final length, so no partial copy of the text is left.
pub fn decode_utf16(units: &[u16]) -> Option<String> {
    if units.len() > MAX_TEXT_UNITS {
        return None;
    }
    let mut len = 0;
    for c in char::decode_utf16(units.iter().copied()) {
        len += c.ok()?.len_utf8();
    }
    let mut s = String::with_capacity(len);
    // The first pass checked every unit.
    s.extend(char::decode_utf16(units.iter().copied()).flatten());
    Some(s)
}

#[cfg(test)]
mod tests;
