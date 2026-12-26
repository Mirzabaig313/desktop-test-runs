//! The two counts of text at the boundary: `zwp_text_input_v3` counts in UTF-8 bytes, the app in
//! UTF-16 code units. Every byte count from the compositor is checked here against the text it
//! counts in: one past that text or inside a code point is refused, never rounded.
//!
//! And the surrounding text the host sends, which the protocol bounds by bytes and the request's
//! C string by its NUL.

use framebind_core::image::Zeroizing;

/// The most bytes of surrounding text the host sends: the protocol's own bound ("text can not
/// be longer than 4000 bytes"), which also bounds a delete's lengths, since the input method
/// knows no more text than that.
pub(crate) const MAX_SURROUNDING_BYTES: usize = 4_000;

/// The UTF-16 code units of `text`.
pub(crate) fn units_of(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// The UTF-16 units of the first `bytes` bytes of `text`: an offset into it, or the length of a
/// stretch after a cursor. `None` past its end or inside a code point.
pub(crate) fn units_after(text: &str, bytes: usize) -> Option<usize> {
    text.get(..bytes).map(units_of)
}

/// The UTF-16 units of the last `bytes` bytes of `text`, the stretch before a cursor. `None` past
/// its start or inside a code point.
pub(crate) fn units_before(text: &str, bytes: usize) -> Option<usize> {
    let start = text.len().checked_sub(bytes)?;
    text.get(start..).map(units_of)
}

/// The surrounding text as the host sends it: at most [`MAX_SURROUNDING_BYTES`] bytes with no
/// NUL, and the cursor's and the selection anchor's byte offsets in it. No `Debug`: it is the
/// field's text.
pub(crate) struct Surrounding {
    /// The text, wiped when it drops.
    pub(crate) text: Zeroizing<String>,
    /// The cursor's byte offset: the selection's end.
    pub(crate) cursor: i32,
    /// The anchor's byte offset: the selection's start.
    pub(crate) anchor: i32,
}

/// The surrounding text of a field whose selection is `selected`, between `before` and `after`
/// (for a composing field, `selected` is empty and the two sides leave the composition out: the
/// protocol replaces the preedit with the cursor). The cursor is the selection's end.
///
/// It keeps the end of the selection nearest the cursor, then shares what is left of the bound
/// between the two sides, the text after the cursor first taking up to half. Each cut falls on a
/// code point's boundary, and at a NUL: the request's C string cannot hold one, so the text stops
/// at the NUL nearest the cursor on each side. When the selection itself is cut, by the bound or
/// a NUL, nothing before it is sent and the anchor is where the kept part starts.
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

/// The longest end of `text` of at most `max` bytes that starts on a code point and holds no NUL.
fn tail(text: &str, max: usize) -> &str {
    let text = text.rsplit('\0').next().unwrap_or(text);
    let mut start = text.len().saturating_sub(max);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// The longest start of `text` of at most `max` bytes that ends on a code point and holds no NUL.
fn head(text: &str, max: usize) -> &str {
    let text = text.split('\0').next().unwrap_or(text);
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
