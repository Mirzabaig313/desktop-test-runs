//! A text input's edit filter ([`EditFilter`], [`BuildCx::set_edit_filter`]): which characters
//! the field takes, and how many characters it holds. The app applies it to each insertion on
//! its way into the buffer (`app/filter.rs`); this module holds the filter and the cut.
//!
//! A character here is a grapheme cluster, what a person sees as one character (Flutter's
//! `maxLength` counts the same): an emoji family or a letter with a combining accent is one.

use std::fmt;
use std::rc::Rc;

use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

use crate::element::ElementId;
use crate::view::BuildCx;

/// Which characters a text input takes from the user, and how many characters it holds.
///
/// Every path that puts the user's text into a focused field runs it: the keyboard's commit and
/// composition ([`App::ime_edit`](crate::App::ime_edit)), a typed character
/// ([`App::key_event`](crate::App::key_event)) and a paste ([`App::paste`](crate::App::paste)).
/// The characters [`accept`](EditFilter::with_accept) refuses are left out of the insertion;
/// then the insertion is cut so the field holds at most
/// [`max_chars`](EditFilter::with_max_chars) characters, keeping the insertion's first
/// characters that fit. A character is a grapheme cluster: an emoji family, or a letter and the
/// combining accent typed after it, counts as one, and is kept or left out whole. What the
/// insertion replaces (the selection, or the keyboard's composition) makes room. An insertion
/// the filter empties still replaces what it would have replaced; a typed character or a paste
/// it leaves nothing of, over an empty selection with nothing composing, changes nothing.
///
/// When the filter changes the keyboard's commit or composition, the keyboard is restarted on
/// the field ([`PlatformRequest::StartInput`](crate::PlatformRequest::StartInput) with
/// `focus_moved` false) in place of a selection report: its idea of the text is wrong. Inside
/// the keyboard's batch the restart waits for the batch's outermost end. A filter that
/// disposes its field's buffer drops the edit.
///
/// Deletes and moves are not filtered, nor are the app's own writes to the field's
/// `Signal<EditBuffer>`: a value the app sets is kept as it is, even over the limit, and the
/// field then takes no insertion until deletes bring it under. The buffer's own byte limit
/// ([`EditBuffer::with_max_len`](framebind_text::EditBuffer::with_max_len)) still applies after
/// the filter.
///
/// The keyboard's composition is filtered as it is typed, before it is converted: a filter that
/// refuses the letters an input method composes with (the Latin letters of pinyin or of kana
/// input), or a limit shorter than the text before conversion, leaves that input method nothing
/// to convert, and each such keystroke restarts the keyboard.
///
/// `accept` gets one character at a time, by value, so a secret field's filter keeps no copy of
/// the text. It runs inside the app's runtime, untracked: it may read signals, and should only
/// read. A filter that panics leaves the buffer as it was, and the panic goes on to the caller
/// of the call that ran it, after the app has flushed.
///
/// Its `Debug` prints whether `accept` is set and the limit, never a character.
#[non_exhaustive]
pub struct EditFilter {
    accept: Option<Box<dyn Fn(char) -> bool>>,
    max_chars: Option<usize>,
}

impl EditFilter {
    /// A filter that takes every character, with no limit.
    pub const fn new() -> EditFilter {
        EditFilter {
            accept: None,
            max_chars: None,
        }
    }

    /// With a limit: the field holds at most `n` characters (grapheme clusters) after an
    /// insertion. `0` refuses every insertion.
    #[must_use]
    pub fn with_max_chars(self, n: usize) -> EditFilter {
        EditFilter {
            max_chars: Some(n),
            ..self
        }
    }

    /// With `accept`, which says for each character of an insertion whether the field takes
    /// it (`c.is_ascii_digit()` for a code field). It replaces an earlier `accept`.
    #[must_use]
    pub fn with_accept(self, accept: impl Fn(char) -> bool + 'static) -> EditFilter {
        EditFilter {
            accept: Some(Box::new(accept)),
            ..self
        }
    }

    /// Whether the filter takes `c`.
    pub(crate) fn accepts(&self, c: char) -> bool {
        self.accept.as_ref().is_none_or(|accept| accept(c))
    }

    /// Whether the filter can refuse a character, so an insertion must be looked at.
    pub(crate) fn has_accept(&self) -> bool {
        self.accept.is_some()
    }

    /// How much of `text` (in bytes, at a character boundary as read after `before`) fits
    /// between `before` and `after`, the field's text on either side of what the insertion
    /// replaces, within the limit. All of it without a limit; nothing when even `before` and
    /// `after` together pass it.
    pub(crate) fn fitting_len(&self, text: &str, before: &str, after: &str) -> usize {
        let Some(max) = self.max_chars else {
            return text.len();
        };
        // A character is at least one byte: within the limit in bytes, it fits with no walk
        // through the field's text.
        if before.len() + text.len() + after.len() <= max {
            return text.len();
        }
        let fits = |len: usize| characters([before, &text[..len], after]) <= max;
        if fits(text.len()) {
            return text.len();
        }
        // `lo` fits or is 0; `hi` does not fit. Halving finds a length that fits, the longest
        // one when the count grows with the length kept. It nearly always does; where it does
        // not (a joiner kept at the end joins the character after the caret, so a longer cut
        // counts fewer), the length found still fits and may be shorter than the longest.
        let (mut lo, mut hi) = (0, text.len());
        while let Some(mid) = boundary_between(before, text, lo, hi) {
            if fits(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }
}

impl Default for EditFilter {
    fn default() -> Self {
        EditFilter::new()
    }
}

impl fmt::Debug for EditFilter {
    /// Whether `accept` is set, and the limit: no character.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditFilter")
            .field("accept", &self.accept.is_some())
            .field("max_chars", &self.max_chars)
            .finish()
    }
}

/// What [`characters`] answers when the cursor asks for what the parts cannot give, which the
/// parts' layout rules out: more than any limit, so the insertion is refused rather than let
/// past the limit.
const UNCOUNTED: usize = usize::MAX;

/// How many characters (extended grapheme clusters) `parts` hold joined, counted across the
/// joins without joining them: a secret's text is never copied to be counted. [`UNCOUNTED`]
/// if the count cannot be made.
fn characters(parts: [&str; 3]) -> usize {
    let total = parts.iter().map(|p| p.len()).sum();
    let starts = [0, parts[0].len(), parts[0].len() + parts[1].len()];
    let mut cursor = GraphemeCursor::new(0, total, true);
    let (mut part, mut count) = (0, 0);
    loop {
        match cursor.next_boundary(parts[part], starts[part]) {
            Ok(Some(_)) => count += 1,
            Ok(None) => return count,
            Err(GraphemeIncomplete::NextChunk) if part < 2 => part += 1,
            Err(GraphemeIncomplete::PreContext(end)) => {
                // The cursor reads backwards from `end`, which is where a part ends.
                let Some(i) = (0..part)
                    .rev()
                    .find(|&i| !parts[i].is_empty() && starts[i] + parts[i].len() == end)
                else {
                    return UNCOUNTED;
                };
                cursor.provide_context(parts[i], starts[i]);
            }
            // A chunk always holds the cursor and no step asks for the chunk before.
            Err(_) => return UNCOUNTED,
        }
    }
}

/// A character boundary of `text`, read after `before` (a character may start in `before` and
/// go on into `text`), strictly between the boundaries `lo` and `hi` of `text`, near their
/// middle; `None` when there is none.
fn boundary_between(before: &str, text: &str, lo: usize, hi: usize) -> Option<usize> {
    let mut mid = lo + (hi - lo) / 2;
    while !text.is_char_boundary(mid) {
        mid -= 1;
    }
    let (start, total) = (before.len(), before.len() + text.len());
    let cursor = || GraphemeCursor::new(start + mid, total, true);
    let in_text = |at: Option<usize>| at.map(|at| at - start);
    if mid > lo && in_context(before, cursor(), |c| c.is_boundary(text, start)) == Some(true) {
        return Some(mid);
    }
    let after = in_context(before, cursor(), |c| c.next_boundary(text, start)).flatten();
    if let Some(b) = in_text(after).filter(|&b| b < hi) {
        return Some(b);
    }
    let earlier = in_context(before, cursor(), |c| c.prev_boundary(text, start)).flatten();
    in_text(earlier.filter(|&b| b >= start)).filter(|&b| b > lo)
}

/// Runs `step` on `cursor`, which reads a chunk that starts where `before` ends, giving it
/// `before` when it asks for what comes earlier. `None` when it asks for more than that: a
/// step that would leave the chunk.
fn in_context<T>(
    before: &str,
    mut cursor: GraphemeCursor,
    mut step: impl FnMut(&mut GraphemeCursor) -> Result<T, GraphemeIncomplete>,
) -> Option<T> {
    loop {
        match step(&mut cursor) {
            Ok(found) => return Some(found),
            Err(GraphemeIncomplete::PreContext(end)) if end == before.len() && end > 0 => {
                cursor.provide_context(before, 0);
            }
            Err(_) => return None,
        }
    }
}

impl BuildCx<'_> {
    /// Sets the [edit filter](EditFilter) of `e`'s [text input](BuildCx::text_input), before or
    /// after the input is registered; a later call replaces it, and the next insertion uses
    /// the new one (`EditFilter::new()` lets everything through). The old filter is dropped
    /// here. A removed `e` is ignored.
    pub fn set_edit_filter(&mut self, e: ElementId, filter: EditFilter) {
        let mut slot = Some(Rc::new(filter));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.edit_filter, &mut slot);
        }
        // The replaced filter holds a user closure: it goes with no borrow held.
        drop(slot);
    }
}
