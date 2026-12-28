//! Converts between the UTF-8 bytes of `zwp_text_input_v3` and the app's UTF-16 units. An offset
//! past the text or inside a character is refused, not rounded.

use framebind_core::image::Zeroizing;

/// The protocol's limit. An input method that knows no more text cannot delete more either.
pub(crate) const MAX_SURROUNDING_BYTES: usize = 4_000;

/// The length of `text` in UTF-16 units.
pub(crate) fn units_of(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// The UTF-16 length of the first `bytes` bytes. `None` past the end or inside a character.
pub(crate) fn units_after(text: &str, bytes: usize) -> Option<usize> {
    text.get(..bytes).map(units_of)
}

/// The UTF-16 length of the last `bytes` bytes. `None` past the start or inside a character.
pub(crate) fn units_before(text: &str, bytes: usize) -> Option<usize> {
    let start = text.len().checked_sub(bytes)?;
    text.get(start..).map(units_of)
}

/// The surrounding text as it is sent: at most [`MAX_SURROUNDING_BYTES`] and without a NUL. No
/// `Debug`, because it is the field's text.
pub(crate) struct Surrounding {
    pub(crate) text: Zeroizing<String>,
    /// The end of the selection, in bytes.
    pub(crate) cursor: i32,
    /// The start of the selection, in bytes.
    pub(crate) anchor: i32,
}

/// Cuts the text around the cursor to [`MAX_SURROUNDING_BYTES`]. The cursor is at the end of
/// `selected`, which is empty for a composing field.
///
/// The end of the selection is kept first. The rest of the space is shared, with up to half of it
/// for the text after the cursor. The text also stops at the nearest NUL on each side, because it
/// is sent as a C string. If the selection itself is cut, nothing before it is sent.
pub(crate) fn surrounding(before: &str, selected: &str, after: &str) -> Surrounding {
    let kept = tail(selected, MAX_SURROUNDING_BYTES);
    let budget = MAX_SURROUNDING_BYTES - kept.len();
    let before = if kept.len() == selected.len() {
        let after_half = head(after, budget / 2).len();
        tail(before, budget - after_half)
    } else {
        ""
    };
    let after = head(after, budget - before.len());
    let mut text = Zeroizing::new(String::with_capacity(
        before.len() + kept.len() + after.len(),
    ));
    text.push_str(before);
    text.push_str(kept);
    text.push_str(after);
    // Both are at most `MAX_SURROUNDING_BYTES`.
    let anchor = i32::try_from(before.len()).unwrap_or(0);
    let cursor = i32::try_from(before.len() + kept.len()).unwrap_or(0);
    Surrounding {
        text,
        cursor,
        anchor,
    }
}

/// The longest end of `text` within `max` bytes and without a NUL.
fn tail(text: &str, max: usize) -> &str {
    let text = text.rsplit('\0').next().unwrap_or(text);
    let mut start = text.len().saturating_sub(max);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// The longest start of `text` within `max` bytes and without a NUL.
fn head(text: &str, max: usize) -> &str {
    let text = text.split('\0').next().unwrap_or(text);
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
