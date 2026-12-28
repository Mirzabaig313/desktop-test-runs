//! The editing model behind a text field: the text, the selection and the keyboard's composing
//! range.
//!
//! The keyboard's calls use UTF-16 offsets and follow the rules of AOSP's `BaseInputConnection`.
//! Every offset is clamped and rounded, so no keyboard input can panic. The field's own commands
//! use UTF-8 bytes and whole graphemes. A caret or selection end always sits on a grapheme
//! boundary, a composing range only on a char boundary, since keyboards compose inside a word.

use std::fmt;
use std::ops::Range;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete, UnicodeSegmentation};
use zeroize::Zeroizing;

use crate::secret_memory::{self, SecretBlock};

/// The most bytes a buffer holds unless [`EditBuffer::with_max_len`] says otherwise (1 MiB).
pub const DEFAULT_MAX_LEN_BYTES: usize = 1 << 20;

/// Shown in place of a secret's characters.
const BULLET: char = '\u{2022}';

/// One counter for all buffers, so that a view that caches on a revision cannot mistake a new
/// buffer for an old one.
static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);

fn next_revision() -> u64 {
    // Only uniqueness matters, not ordering against other memory.
    NEXT_REVISION.fetch_add(1, Ordering::Relaxed)
}

/// A caret motion for [`EditBuffer::move_caret`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CaretMotion {
    /// One grapheme back, or to the start of a selection.
    Left,
    /// One grapheme on, or to the end of a selection.
    Right,
    /// Past any whitespace and punctuation back, then to the start of one word.
    WordLeft,
    /// Past any whitespace and punctuation on, then to the end of one word.
    WordRight,
    /// To the start of the text.
    Start,
    /// To the end of the text.
    End,
}

/// A text field's text, selection and composing range.
///
/// A secret buffer (a password) never hands its text to the keyboard, and wipes its bytes when they
/// are replaced, before its `String` would reallocate, and on drop. Copies that a caller makes of
/// [`Self::text`] are the caller's to wipe. `Debug` prints only whether the buffer is secret.
///
/// ```
/// use framebind_text::EditBuffer;
///
/// let mut note = EditBuffer::new("Hello");
/// note.insert(", world");
/// assert_eq!(note.text(), "Hello, world");
/// note.select_all();
/// assert_eq!(note.selected_text(), "Hello, world");
///
/// let mut password = EditBuffer::new_secret();
/// password.insert("correct horse");
/// assert!(password.is_secret());
/// assert!(!format!("{password:?}").contains("horse"));
/// ```
pub struct EditBuffer {
    text: String,
    /// Where the selection started. It stays put while the selection is extended.
    anchor: usize,
    /// The moving end of the selection, where the caret is drawn.
    focus: usize,
    composing: Option<Range<usize>>,
    max_len: usize,
    secret: bool,
    revision: u64,
    /// The grapheme count for [`Self::masked`], which a masked field asks for on every paint. Reset
    /// by every text change. A `OnceLock` and not a `Cell`, so that the buffer stays `Sync`.
    graphemes: OnceLock<usize>,
    /// The page lock on `text`'s allocation while the buffer is secret.
    block: SecretBlock,
}

impl EditBuffer {
    /// A buffer holding `text`, cut to [`DEFAULT_MAX_LEN_BYTES`], with the caret at the end.
    pub fn new(text: &str) -> Self {
        let text = String::from(fit(text, DEFAULT_MAX_LEN_BYTES));
        let end = text.len();
        EditBuffer {
            text,
            anchor: end,
            focus: end,
            composing: None,
            max_len: DEFAULT_MAX_LEN_BYTES,
            secret: false,
            revision: next_revision(),
            graphemes: OnceLock::new(),
            block: SecretBlock::default(),
        }
    }

    /// An empty secret buffer.
    pub fn new_secret() -> Self {
        let mut b = EditBuffer::new("");
        b.secret = true;
        b
    }

    /// Turns a plain buffer into a secret one. The text moves into a new `String` and the old one
    /// is wiped. Text, selection, composing range and [`Self::revision`] stay the same. Does
    /// nothing on a secret buffer.
    ///
    /// Copies that the buffer made while it was plain, such as an earlier reallocation, are not
    /// reached.
    pub fn make_secret(&mut self) {
        if self.secret {
            return;
        }
        let mut moved = String::with_capacity(self.text.len());
        // Locked before the text is copied in, so no secret byte sits in an unlocked page.
        let block = SecretBlock::lock(&moved);
        moved.push_str(&self.text);
        let old = std::mem::replace(&mut self.text, moved);
        self.block = block;
        wipe_replaced(old);
        self.secret = true;
    }

    /// Limits the buffer to `bytes`. Text past the limit is cut on a grapheme boundary.
    #[must_use]
    pub fn with_max_len(mut self, bytes: usize) -> Self {
        self.max_len = bytes;
        let len = self.text.len();
        if len > bytes {
            let keep = fit(&self.text, bytes).len();
            self.splice(keep..len, "");
            self.set_sel(self.anchor.min(keep), self.focus.min(keep));
            self.composing = self
                .composing
                .take()
                .map(|c| c.start.min(keep)..c.end.min(keep))
                .filter(|c| !c.is_empty());
        }
        self
    }

    /// The whole text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether this is a secret buffer.
    pub fn is_secret(&self) -> bool {
        self.secret
    }

    /// The selection in bytes, start before end. Empty when it is just a caret.
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.focus)..self.anchor.max(self.focus)
    }

    /// The selection's fixed end, in bytes.
    pub fn anchor(&self) -> usize {
        self.anchor
    }

    /// The selection's moving end, where the caret is, in bytes.
    pub fn focus(&self) -> usize {
        self.focus
    }

    /// The keyboard's composing range in bytes, if it has one.
    pub fn composing(&self) -> Option<Range<usize>> {
        self.composing.clone()
    }

    /// Changes on every text change, and only grows. Unique across buffers: two buffers share a
    /// revision only when one is an unedited clone of the other, so equal revisions mean equal
    /// texts.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Replaces the whole text, cut to the limit. The caret goes to the end and any composition
    /// ends.
    pub fn set_text(&mut self, text: &str) {
        self.composing = None;
        let n = self.splice(0..self.text.len(), text);
        self.set_sel(n, n);
    }

    // Keyboard calls. Offsets are UTF-16 code units.

    /// `commitText`: replaces the composing range, or the selection when there is none, and ends
    /// the composition. See [`Self::set_composing_text`] for `new_cursor`.
    pub fn commit_text(&mut self, text: &str, new_cursor: i32) {
        self.replace_for_ime(text, new_cursor, false);
    }

    /// `setComposingText`: like [`Self::commit_text`], but the new text becomes the composing
    /// range. Empty text ends the composition.
    ///
    /// The caret goes to `end + new_cursor - 1` when `new_cursor` is positive, else to `start +
    /// new_cursor`, in UTF-16 against the new text and clamped to it.
    pub fn set_composing_text(&mut self, text: &str, new_cursor: i32) {
        self.replace_for_ime(text, new_cursor, true);
    }

    /// `setComposingRegion`: marks existing text as composing. Reversed ends are swapped, both are
    /// clamped, and equal ends end the composition.
    pub fn set_composing_region_utf16(&mut self, start_utf16: usize, end_utf16: usize) {
        let (a, b) = (start_utf16.min(end_utf16), start_utf16.max(end_utf16));
        let (start, end) = (from16(&self.text, a), from16(&self.text, b));
        self.composing = (start < end).then_some(start..end);
    }

    /// `finishComposingText`: keeps the text and drops the composing mark.
    pub fn finish_composing(&mut self) {
        self.composing = None;
    }

    /// `deleteSurroundingText`: deletes `before_utf16` units before the selection and composing
    /// range, and `after_utf16` units after them. An end inside a surrogate pair rounds down, so a
    /// pair is deleted whole before and kept whole after.
    pub fn delete_surrounding_utf16(&mut self, before_utf16: usize, after_utf16: usize) {
        let (lo, hi) = self.surrounding();
        let lo16 = byte_to16(&self.text, lo);
        let hi16 = byte_to16(&self.text, hi);
        let start = from16(&self.text, lo16.saturating_sub(before_utf16));
        let end = from16(&self.text, hi16.saturating_add(after_utf16));
        self.delete_around(start..lo, hi..end);
    }

    /// `deleteSurroundingTextInCodePoints`: [`Self::delete_surrounding_utf16`] counted in code
    /// points.
    pub fn delete_surrounding_code_points(&mut self, before: usize, after: usize) {
        let (lo, hi) = self.surrounding();
        let start = match before {
            0 => lo,
            n => self.text[..lo]
                .char_indices()
                .rev()
                .nth(n - 1)
                .map_or(0, |(i, _)| i),
        };
        let end = self.text[hi..]
            .char_indices()
            .nth(after)
            .map_or(self.text.len(), |(i, _)| hi + i);
        self.delete_around(start..lo, hi..end);
    }

    /// `setSelection`: ignored when either end is past the text, as in AOSP. The ends may be
    /// reversed. The composing range stays.
    pub fn set_selection_utf16(&mut self, start_utf16: usize, end_utf16: usize) {
        let len_utf16 = self.len_utf16();
        if start_utf16 > len_utf16 || end_utf16 > len_utf16 {
            return;
        }
        self.set_sel(
            from16(&self.text, start_utf16),
            from16(&self.text, end_utf16),
        );
    }

    /// The selection in UTF-16, start before end.
    pub fn selection_utf16(&self) -> (usize, usize) {
        let s = self.selection();
        (byte_to16(&self.text, s.start), byte_to16(&self.text, s.end))
    }

    /// The keyboard's composing range in UTF-16, if it is composing.
    pub fn composing_utf16(&self) -> Option<(usize, usize)> {
        let c = self.composing.as_ref()?;
        Some((byte_to16(&self.text, c.start), byte_to16(&self.text, c.end)))
    }

    /// The text's length in UTF-16 code units.
    pub fn len_utf16(&self) -> usize {
        byte_to16(&self.text, self.text.len())
    }

    /// Up to `n` UTF-16 units of text just before the selection. For a secret, one `•` per unit.
    /// Never ends in half a surrogate pair, so it can be one unit short.
    pub fn text_before_utf16(&self, n: usize) -> String {
        let end = self.selection().start;
        let (mut start, mut units) = (end, 0);
        for (i, c) in self.text[..end].char_indices().rev() {
            if units + c.len_utf16() > n {
                break;
            }
            units += c.len_utf16();
            start = i;
        }
        self.for_ime(start..end)
    }

    /// The text just after the selection, as [`Self::text_before_utf16`].
    pub fn text_after_utf16(&self, n: usize) -> String {
        let start = self.selection().end;
        let (mut end, mut units) = (start, 0);
        for c in self.text[start..].chars() {
            if units + c.len_utf16() > n {
                break;
            }
            units += c.len_utf16();
            end += c.len_utf8();
        }
        self.for_ime(start..end)
    }

    /// The selected text for the keyboard. For a secret, one `•` per UTF-16 unit.
    pub fn selected_text_for_ime(&self) -> String {
        self.for_ime(self.selection())
    }

    /// The text between two UTF-16 offsets, each rounded as in [`Self::byte_of_utf16`]. Empty when
    /// `end` is before `start`. For a secret, one `•` per UTF-16 unit.
    pub fn text_utf16(&self, start: usize, end: usize) -> String {
        let (start, end) = (self.byte_of_utf16(start), self.byte_of_utf16(end));
        if end < start {
            return String::new();
        }
        self.for_ime(start..end)
    }

    /// The byte offset of a UTF-16 offset, clamped to the text. Inside a surrogate pair it rounds
    /// down.
    pub fn byte_of_utf16(&self, units: usize) -> usize {
        from16(&self.text, units)
    }

    /// The UTF-16 offset of a byte offset, clamped to the text. A byte inside a character counts
    /// that character.
    pub fn utf16_of_byte(&self, byte: usize) -> usize {
        byte_to16(&self.text, byte)
    }

    // Editing commands. Offsets are bytes. Each command ends any composition first.

    /// Types `text` over the selection, as much of it as fits, and puts the caret after it.
    pub fn insert(&mut self, text: &str) {
        self.composing = None;
        let range = self.selection();
        let n = self.splice(range.clone(), text);
        self.set_sel(range.start + n, range.start + n);
    }

    /// Deletes the selection, or the grapheme before the caret.
    pub fn backspace(&mut self) {
        self.composing = None;
        let s = self.selection();
        let range = if s.is_empty() {
            self.prev_grapheme(s.start)..s.start
        } else {
            s
        };
        self.delete(range);
    }

    /// Deletes the selection, or the grapheme after the caret.
    pub fn delete_forward(&mut self) {
        self.composing = None;
        let s = self.selection();
        let range = if s.is_empty() {
            s.start..self.next_grapheme(s.start)
        } else {
            s
        };
        self.delete(range);
    }

    /// Moves the caret. With `extend` the anchor stays and the selection grows or shrinks.
    pub fn move_caret(&mut self, m: CaretMotion, extend: bool) {
        self.composing = None;
        let s = self.selection();
        let collapse = !extend && !s.is_empty();
        let to = match m {
            CaretMotion::Left if collapse => s.start,
            CaretMotion::Right if collapse => s.end,
            CaretMotion::Left => self.prev_grapheme(self.focus),
            CaretMotion::Right => self.next_grapheme(self.focus),
            CaretMotion::WordLeft => self.word_left(self.focus),
            CaretMotion::WordRight => self.word_right(self.focus),
            CaretMotion::Start => 0,
            CaretMotion::End => self.text.len(),
        };
        let anchor = if extend { self.anchor } else { to };
        self.set_sel(anchor, to);
    }

    /// Puts the caret at `byte`, clamped and rounded down to a grapheme boundary.
    pub fn set_caret(&mut self, byte: usize) {
        self.composing = None;
        self.set_sel(byte, byte);
    }

    /// Selects from `anchor` to `focus`, each clamped and rounded down to a grapheme boundary.
    pub fn select(&mut self, anchor: usize, focus: usize) {
        self.composing = None;
        self.set_sel(anchor, focus);
    }

    /// Selects the whole text.
    pub fn select_all(&mut self) {
        self.composing = None;
        self.set_sel(0, self.text.len());
    }

    /// Selects the word at `byte`, or the word that ends there, so a double tap just past "hello"
    /// in "hello," still selects it. Elsewhere it selects one grapheme.
    pub fn select_word_at(&mut self, byte: usize) {
        self.composing = None;
        let len = self.text.len();
        if len == 0 {
            self.set_sel(0, 0);
            return;
        }
        let at = floor_char(&self.text, byte.min(len - 1));
        let mut before = None;
        let mut here = None;
        for (i, w) in self.text.split_word_bound_indices() {
            if at < i + w.len() {
                here = Some((i, w));
                break;
            }
            before = Some((i, w));
        }
        match (before, here) {
            (_, Some((i, w))) if is_word(w) => self.set_sel(i, i + w.len()),
            (Some((i, w)), Some((start, _))) if start == at && is_word(w) => {
                self.set_sel(i, i + w.len());
            }
            _ => {
                let g = self.floor_grapheme(at);
                self.set_sel(g, self.next_grapheme(g));
            }
        }
    }

    /// The selected text itself, for Copy.
    pub fn selected_text(&self) -> &str {
        &self.text[self.selection()]
    }

    /// Deletes the selection and returns it, wiped when the returned value drops. A field never
    /// offers Cut for a secret.
    pub fn cut(&mut self) -> Zeroizing<String> {
        self.composing = None;
        let s = self.selection();
        let cut = Zeroizing::new(self.text[s.clone()].to_owned());
        self.delete(s);
        cut
    }

    /// What a masked secret paints: one `•` per grapheme.
    pub fn masked(&self) -> String {
        std::iter::repeat_n(BULLET, self.grapheme_count()).collect()
    }

    /// Counted once per text change.
    fn grapheme_count(&self) -> usize {
        *self
            .graphemes
            .get_or_init(|| self.text.graphemes(true).count())
    }

    /// The text's graphemes with their byte offsets, the units of the caret and of
    /// [`Self::masked`].
    pub fn grapheme_indices(&self) -> impl Iterator<Item = (usize, &str)> {
        self.text.grapheme_indices(true)
    }

    /// Where each word starts, in bytes. [`CaretMotion::WordLeft`] stops at these.
    pub fn word_starts(&self) -> impl Iterator<Item = usize> {
        self.text
            .split_word_bound_indices()
            .filter(|&(_, w)| is_word(w))
            .map(|(i, _)| i)
    }

    /// The byte in [`Self::masked`] for a byte of the text. Inside a grapheme it rounds down.
    pub fn masked_of_byte(&self, byte: usize) -> usize {
        if byte >= self.text.len() {
            return self.grapheme_count() * BULLET.len_utf8();
        }
        let whole = self
            .text
            .grapheme_indices(true)
            .take_while(|&(i, g)| i + g.len() <= byte)
            .count();
        whole * BULLET.len_utf8()
    }

    /// [`Self::masked_of_byte`] of each of `bytes`, in any order, in one pass over the text.
    ///
    /// ```
    /// # use framebind_text::EditBuffer;
    /// let b = EditBuffer::new("ae\u{301}z");
    /// let bytes = [9, 2, 0, 4, 1, 5];
    /// assert_eq!(b.masked_of_bytes(bytes), bytes.map(|i| b.masked_of_byte(i)));
    /// ```
    pub fn masked_of_bytes<const N: usize>(&self, bytes: [usize; N]) -> [usize; N] {
        let mut order: [usize; N] = std::array::from_fn(|i| i);
        order.sort_unstable_by_key(|&i| bytes[i]);
        let mut ends = self
            .text
            .grapheme_indices(true)
            .map(|(i, g)| i + g.len())
            .peekable();
        let mut whole = 0;
        let mut out = [0; N];
        for i in order {
            while ends.next_if(|&end| end <= bytes[i]).is_some() {
                whole += 1;
            }
            out[i] = whole * BULLET.len_utf8();
        }
        out
    }

    /// Turns each line break (`\r\n`, `\r` or `\n`) into one space, for a one-line field. The
    /// selection and the composition move with the text.
    ///
    /// ```
    /// # use framebind_text::EditBuffer;
    /// let mut b = EditBuffer::new_secret();
    /// b.insert("pa\r\nss\nword");
    /// b.set_composing_region_utf16(4, 6); // "ss", in UTF-16 units
    /// b.collapse_line_breaks();
    /// assert_eq!(b.text(), "pa ss word");
    /// assert_eq!(b.selection(), 10..10, "the caret stays at the end");
    /// assert_eq!(b.composing(), Some(3..5));
    /// assert_eq!(b.composing_utf16(), Some((3, 5)));
    /// assert!(b.is_secret());
    /// ```
    pub fn collapse_line_breaks(&mut self) {
        // `\r` and `\n` are never inside a multi-byte char, so bytes can be scanned.
        let bytes = self.text.as_bytes();
        if !bytes.iter().any(|&c| c == b'\r' || c == b'\n') {
            return;
        }
        // The `\n` of each `\r\n`, by byte, in order.
        let dropped: Vec<usize> = (1..bytes.len())
            .filter(|&i| bytes[i] == b'\n' && bytes[i - 1] == b'\r')
            .collect();
        let mut out = String::with_capacity(self.text.len() - dropped.len());
        let block = SecretBlock::lock_if_secret(self.secret, &out);
        let mut cr = false;
        for c in self.text.chars() {
            match c {
                '\n' if cr => {}
                '\r' | '\n' => out.push(' '),
                _ => out.push(c),
            }
            cr = c == '\r';
        }
        if self.secret {
            self.swap_secret_text(out, block);
        } else {
            self.text = out;
        }
        // Every dropped char is one byte and one UTF-16 unit.
        let map = |o: usize| o - dropped.partition_point(|&d| d < o);
        self.set_sel(map(self.anchor), map(self.focus));
        self.composing = self
            .composing
            .take()
            .map(|r| map(r.start)..map(r.end))
            .filter(|r| !r.is_empty());
        self.revision = next_revision();
        self.graphemes = OnceLock::new();
    }

    /// The byte of the text for a byte in [`Self::masked`]. Inside a bullet it rounds down.
    pub fn byte_of_masked(&self, masked_byte: usize) -> usize {
        if masked_byte / BULLET.len_utf8() >= self.grapheme_count() {
            return self.text.len();
        }
        self.text
            .grapheme_indices(true)
            .nth(masked_byte / BULLET.len_utf8())
            .map_or(self.text.len(), |(i, _)| i)
    }

    /// Behind [`Self::commit_text`] and [`Self::set_composing_text`].
    fn replace_for_ime(&mut self, text: &str, new_cursor: i32, composing: bool) {
        let range = self.composing.clone().unwrap_or_else(|| self.selection());
        let n = self.splice(range.clone(), text);
        let new = range.start..range.start + n;
        let start16 = byte_to16(&self.text, new.start);
        let end16 = start16 + self.text[new.clone()].encode_utf16().count();
        // `i64` holds any `i32` plus any text length, so neither sum can overflow.
        let caret = if new_cursor > 0 {
            end16 as i64 + i64::from(new_cursor) - 1
        } else {
            start16 as i64 + i64::from(new_cursor)
        };
        let caret = caret.clamp(0, self.len_utf16() as i64) as usize;
        let caret = from16(&self.text, caret);
        self.set_sel(caret, caret);
        self.composing = (composing && !new.is_empty()).then_some(new);
    }

    fn surrounding(&self) -> (usize, usize) {
        let s = self.selection();
        match &self.composing {
            Some(c) => (s.start.min(c.start), s.end.max(c.end)),
            None => (s.start, s.end),
        }
    }

    /// Deletes `after`, which starts at or after every offset, and then `before`, which ends at or
    /// before every offset. The selection and composing range move with the text.
    fn delete_around(&mut self, before: Range<usize>, after: Range<usize>) {
        self.splice(after, "");
        let n = before.len();
        self.splice(before, "");
        self.anchor -= n;
        self.focus -= n;
        if let Some(c) = &mut self.composing {
            c.start -= n;
            c.end -= n;
        }
        // Text joined across the deletion can make a new grapheme around an end.
        self.set_sel(self.anchor, self.focus);
    }

    fn delete(&mut self, range: Range<usize>) {
        self.splice(range.clone(), "");
        self.set_sel(range.start, range.start);
    }

    /// Replaces `range` with the longest prefix of `with` that ends on a grapheme boundary and fits
    /// under `max_len`, and returns that prefix's length. The caller moves the selection and
    /// composing range.
    fn splice(&mut self, range: Range<usize>, with: &str) -> usize {
        let room = self.max_len.saturating_sub(self.text.len() - range.len());
        let with = fit(with, room);
        if self.text[range.clone()] == *with {
            return with.len();
        }
        if self.secret {
            self.splice_secret(range, with);
        } else {
            self.text.replace_range(range, with);
        }
        self.revision = next_revision();
        self.graphemes = OnceLock::new();
        with.len()
    }

    /// [`Self::splice`] for a secret. The `String` never reallocates, which would leave a copy in
    /// freed memory: it grows into a new one and wipes the old. A shrinking edit wipes the bytes it
    /// leaves behind.
    fn splice_secret(&mut self, range: Range<usize>, with: &str) {
        let old_len = self.text.len();
        let new_len = old_len - range.len() + with.len();
        if new_len > self.text.capacity() {
            let mut grown = String::with_capacity(new_len.max(2 * self.text.capacity()));
            // Locked before any secret byte is copied in.
            let block = SecretBlock::lock(&grown);
            grown.push_str(&self.text[..range.start]);
            grown.push_str(with);
            grown.push_str(&self.text[range.end..]);
            self.swap_secret_text(grown, block);
            return;
        }
        // Neither call reallocates within the capacity checked above.
        self.text.drain(range.clone());
        self.text.insert_str(range.start, with);
        if new_len < old_len {
            // Shifting the tail left a copy of its last bytes past the new end.
            self.text
                .extend(std::iter::repeat_n('\0', old_len - new_len));
            self.text.truncate(new_len);
        }
    }

    /// Replaces a secret buffer's text. `block` is the lock taken on `text` while it was empty. The
    /// old text is wiped, then unlocked, then freed.
    fn swap_secret_text(&mut self, text: String, block: SecretBlock) {
        let mut old = std::mem::replace(&mut self.text, text);
        std::mem::replace(&mut self.block, block).wipe(&mut old);
    }

    /// Each end is clamped and rounded down to a grapheme boundary.
    fn set_sel(&mut self, anchor: usize, focus: usize) {
        self.anchor = self.floor_grapheme(anchor);
        self.focus = self.floor_grapheme(focus);
    }

    fn floor_grapheme(&self, byte: usize) -> usize {
        floor_grapheme(&self.text, byte)
    }

    fn prev_grapheme(&self, byte: usize) -> usize {
        let text = &self.text;
        let byte = byte.min(text.len());
        let at = floor_char(text, byte);
        if at < byte {
            // The boundary at or before that char is already before `byte`.
            return floor_grapheme(text, at);
        }
        with_cursor(text, at, GraphemeCursor::prev_boundary)
            .flatten()
            .unwrap_or(0)
    }

    fn next_grapheme(&self, byte: usize) -> usize {
        let text = &self.text;
        if byte >= text.len() {
            return text.len();
        }
        with_cursor(text, floor_char(text, byte), GraphemeCursor::next_boundary)
            .flatten()
            .unwrap_or(text.len())
    }

    fn word_left(&self, from: usize) -> usize {
        self.text
            .split_word_bound_indices()
            .rev()
            .filter(|&(i, _)| i < from)
            .find(|&(_, w)| is_word(w))
            .map_or(0, |(i, _)| i)
    }

    fn word_right(&self, from: usize) -> usize {
        self.text
            .split_word_bound_indices()
            .filter(|&(i, w)| i + w.len() > from)
            .find(|&(_, w)| is_word(w))
            .map_or(self.text.len(), |(i, w)| i + w.len())
    }

    /// `range` of the text for the keyboard. For a secret, one bullet per UTF-16 unit, so the
    /// keyboard's offsets still line up.
    fn for_ime(&self, range: Range<usize>) -> String {
        let text = &self.text[range];
        if self.secret {
            std::iter::repeat_n(BULLET, text.encode_utf16().count()).collect()
        } else {
            text.to_owned()
        }
    }
}

impl fmt::Debug for EditBuffer {
    /// Never the text, a position or a length. A plain buffer cannot know whether its field makes
    /// it a secret, so it prints none of them either.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditBuffer")
            .field("secret", &self.secret)
            .finish_non_exhaustive()
    }
}

/// Wipes the text that [`EditBuffer::make_secret`] moved out of.
fn wipe_replaced(mut old: String) {
    secret_memory::wipe_text(&mut old);
    #[cfg(test)]
    MADE_SECRET_WIPES.with(|w| w.set(w.get() + 1));
}

#[cfg(test)]
thread_local! {
    static MADE_SECRET_WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn made_secret_wipes() -> usize {
    MADE_SECRET_WIPES.with(std::cell::Cell::get)
}

impl Clone for EditBuffer {
    /// Locked before the text is copied into it.
    fn clone(&self) -> Self {
        let mut text = String::with_capacity(self.text.len());
        let block = SecretBlock::lock_if_secret(self.secret, &text);
        text.push_str(&self.text);
        EditBuffer {
            text,
            anchor: self.anchor,
            focus: self.focus,
            composing: self.composing.clone(),
            max_len: self.max_len,
            secret: self.secret,
            revision: self.revision,
            graphemes: self.graphemes.clone(),
            block,
        }
    }
}

impl Drop for EditBuffer {
    fn drop(&mut self) {
        if self.secret {
            std::mem::take(&mut self.block).wipe(&mut self.text);
        }
    }
}

/// The longest prefix of `text` that ends on a grapheme boundary and is at most `room` bytes.
fn fit(text: &str, room: usize) -> &str {
    &text[..floor_grapheme(text, room)]
}

/// The grapheme boundary at or before `byte`, clamped to the text. A [`GraphemeCursor`] reads only
/// the text around `byte`, where `grapheme_indices` would scan from the start.
fn floor_grapheme(text: &str, byte: usize) -> usize {
    if byte >= text.len() {
        return text.len();
    }
    let at = floor_char(text, byte);
    match with_cursor(text, at, GraphemeCursor::is_boundary) {
        Some(true) => at,
        _ => with_cursor(text, at, GraphemeCursor::prev_boundary)
            .flatten()
            .unwrap_or(0),
    }
}

const WINDOW: usize = 64;

/// Runs `op`, a [`GraphemeCursor`] step, on a cursor at the char boundary `at`, and hands it `text`
/// a [`WINDOW`] at a time as it asks for more. `None` when the cursor gives up.
fn with_cursor<T>(
    text: &str,
    at: usize,
    mut op: impl FnMut(&mut GraphemeCursor, &str, usize) -> Result<T, GraphemeIncomplete>,
) -> Option<T> {
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    let mut lo = floor_char(text, at.saturating_sub(WINDOW));
    let mut hi = ceil_char(text, at.saturating_add(WINDOW));
    walked(hi - lo);
    loop {
        match op(&mut cursor, &text[lo..hi], lo) {
            Ok(v) => return Some(v),
            Err(GraphemeIncomplete::PreContext(end)) if end > 0 && end <= text.len() => {
                let start = floor_char(text, end.saturating_sub(WINDOW));
                walked(end - start);
                cursor.provide_context(&text[start..end], start);
            }
            Err(GraphemeIncomplete::PrevChunk) if lo > 0 => {
                hi = lo;
                lo = floor_char(text, lo.saturating_sub(WINDOW));
                walked(hi - lo);
            }
            Err(GraphemeIncomplete::NextChunk) if hi < text.len() => {
                lo = hi;
                hi = ceil_char(text, hi.saturating_add(WINDOW));
                walked(hi - lo);
            }
            Err(_) => return None,
        }
    }
}

/// Counts bytes handed to a [`GraphemeCursor`], in tests only.
fn walked(bytes: usize) {
    #[cfg(test)]
    WALKED.with(|w| w.set(w.get() + bytes));
    #[cfg(not(test))]
    let _ = bytes;
}

#[cfg(test)]
thread_local! {
    static WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The char boundary at or before `byte`, clamped to the text.
fn floor_char(text: &str, byte: usize) -> usize {
    let mut b = byte.min(text.len());
    while !text.is_char_boundary(b) {
        b -= 1;
    }
    b
}

fn ceil_char(text: &str, byte: usize) -> usize {
    let mut b = byte.min(text.len());
    while !text.is_char_boundary(b) {
        b += 1;
    }
    b
}

fn is_word(segment: &str) -> bool {
    segment.chars().any(char::is_alphanumeric)
}

/// The UTF-16 offset of `byte`. O(n), which is fine for a few calls per key and at most 1 MiB.
fn byte_to16(text: &str, byte: usize) -> usize {
    text.char_indices()
        .take_while(|&(i, _)| i < byte)
        .map(|(_, c)| c.len_utf16())
        .sum()
}

/// The byte offset of the UTF-16 offset `units`, clamped to the text. Inside a surrogate pair it
/// rounds down.
fn from16(text: &str, units: usize) -> usize {
    let mut seen = 0;
    for (i, c) in text.char_indices() {
        seen += c.len_utf16();
        if seen > units {
            return i;
        }
    }
    text.len()
}

#[cfg(test)]
mod tests;
