//! A text input's edit filter: which characters the field takes and how many it holds.
//! `app/filter.rs` applies it to each insertion.

use std::fmt;
use std::rc::Rc;

use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

use crate::element::ElementId;
use crate::view::BuildCx;

/// Which characters a text input takes from the user, and how many it holds. Set it with
/// [`BuildCx::set_edit_filter`].
///
/// It applies to everything the user puts into the field: the keyboard's text
/// ([`App::ime_edit`](crate::App::ime_edit)), typed characters
/// ([`App::key_event`](crate::App::key_event)) and pastes ([`App::paste`](crate::App::paste)).
/// First the characters that [`accept`](EditFilter::with_accept) refuses are left out. Then the
/// insertion is cut to fit [`max_chars`](EditFilter::with_max_chars). A character of the limit is a
/// grapheme cluster, so an emoji family counts as one.
///
/// It does not apply to deletes or to the app's own writes to the buffer. A text that the app sets
/// may be over the limit, and the field then takes nothing until enough is deleted. The buffer's
/// own limit ([`EditBuffer::with_max_len`](framebind_text::EditBuffer::with_max_len)) applies in
/// addition.
///
/// Be careful with input methods that convert text, such as pinyin or kana. Their composition is
/// filtered as it is typed, so a filter that refuses Latin letters, or a limit shorter than the
/// unconverted text, makes them unusable. The keyboard is restarted each time the filter changes
/// its text.
///
/// `accept` runs untracked inside the app's runtime. It may read signals but should not write any.
/// If it panics, the buffer stays as it was. `Debug` prints the limit and whether `accept` is set.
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

    /// Limits the field to `n` characters (grapheme clusters). 0 refuses every insertion.
    #[must_use]
    pub fn with_max_chars(self, n: usize) -> EditFilter {
        EditFilter {
            max_chars: Some(n),
            ..self
        }
    }

    /// Takes only the characters for which `accept` returns true, such as `c.is_ascii_digit()` for
    /// a code field.
    #[must_use]
    pub fn with_accept(self, accept: impl Fn(char) -> bool + 'static) -> EditFilter {
        EditFilter {
            accept: Some(Box::new(accept)),
            ..self
        }
    }

    pub(crate) fn accepts(&self, c: char) -> bool {
        self.accept.as_ref().is_none_or(|accept| accept(c))
    }

    pub(crate) fn has_accept(&self) -> bool {
        self.accept.is_some()
    }

    /// How many bytes of `text` fit between `before` and `after`, the field's text on either side
    /// of the insertion. The result is a character boundary.
    pub(crate) fn fitting_len(&self, text: &str, before: &str, after: &str) -> usize {
        let Some(max) = self.max_chars else {
            return text.len();
        };
        // A character has at least one byte, so this needs no count.
        if before.len() + text.len() + after.len() <= max {
            return text.len();
        }
        let fits = |len: usize| characters([before, &text[..len], after]) <= max;
        if fits(text.len()) {
            return text.len();
        }
        // `lo` fits or is 0, and `hi` does not fit. The search assumes that a longer text has more
        // characters. A joiner at the cut can break that, and the result is then shorter than it
        // could be but still fits.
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
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditFilter")
            .field("accept", &self.accept.is_some())
            .field("max_chars", &self.max_chars)
            .finish()
    }
}

/// More than any limit, so that a failed count refuses the insertion.
const UNCOUNTED: usize = usize::MAX;

/// The number of grapheme clusters in the joined `parts`. The parts are not copied, because they
/// can be a secret. [`UNCOUNTED`] if the count fails.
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
                // `end` is where an earlier part ends.
                let Some(i) = (0..part)
                    .rev()
                    .find(|&i| !parts[i].is_empty() && starts[i] + parts[i].len() == end)
                else {
                    return UNCOUNTED;
                };
                cursor.provide_context(parts[i], starts[i]);
            }
            // Not reached: a chunk always holds the cursor.
            Err(_) => return UNCOUNTED,
        }
    }
}

/// A character boundary of `text` strictly between `lo` and `hi`, near the middle. A character can
/// start in `before` and go on into `text`.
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

/// Runs `step` on `cursor` and gives it `before` when it asks for earlier text. `None` when it
/// needs anything else.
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
    /// Sets the [edit filter](EditFilter) of `e`'s [text input](BuildCx::text_input), in place of
    /// an earlier one. It may be called before the input is registered. A removed `e` is ignored.
    pub fn set_edit_filter(&mut self, e: ElementId, filter: EditFilter) {
        let mut slot = Some(Rc::new(filter));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.rare.edit_filter, &mut slot);
        }
        // The old filter holds a closure of the app, so it is dropped with the tree not borrowed.
        drop(slot);
    }
}
