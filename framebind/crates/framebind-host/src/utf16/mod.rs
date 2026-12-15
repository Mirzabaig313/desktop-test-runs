//! Strict UTF-16 decoding of text a platform shell hands over.

use framebind_core::DEFAULT_MAX_LEN_BYTES;

/// The longest string the platform side may hand over: 1 MiB of UTF-16, so 512 Ki units (2 bytes
/// each). Longer is rejected whole, never cut. Android's `Clipboard.MAX_PASTE_UNITS` matches it.
pub const MAX_TEXT_UNITS: usize = DEFAULT_MAX_LEN_BYTES / 2;

/// `units` as a `String`, or `None` when there are more than [`MAX_TEXT_UNITS`] of them or a
/// surrogate is unpaired. Strict on purpose: a password must never be changed silently (spec
/// §6.1), so a lone surrogate rejects the whole call instead of becoming U+FFFD.
///
/// The bytes are checked before anything is copied, and the string is allocated once at its
/// final size, so a failure leaves no partial copy and the caller can wipe the one it gets.
pub fn decode_utf16(units: &[u16]) -> Option<String> {
    if units.len() > MAX_TEXT_UNITS {
        return None;
    }
    let mut len = 0;
    for c in char::decode_utf16(units.iter().copied()) {
        len += c.ok()?.len_utf8();
    }
    let mut s = String::with_capacity(len);
    // Checked above: every unit pairs.
    s.extend(char::decode_utf16(units.iter().copied()).flatten());
    Some(s)
}

#[cfg(test)]
mod tests;
