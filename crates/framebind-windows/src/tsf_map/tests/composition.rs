//! The store's calls as keyboard edits. Each sequence also runs against a plain
//! `EditBuffer`, the buffer a field keeps its text in, so the edits are checked by what they
//! do to a text and not by their shape alone.

use framebind_core::{EditBuffer, ImeEdit};

use super::super::composition::*;
use super::super::lock::Lock;
use super::super::{FieldState, StoreError, TextChange, TextRange};

const WRITE: Option<Lock> = Some(Lock::ReadWrite);

/// A field whose text is `len` units long and takes edits.
fn writable(len: usize) -> FieldState {
    FieldState {
        len,
        read_only: false,
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// A field's text and the store's map of it.
struct Field {
    buffer: EditBuffer,
    map: CompositionMap,
}

impl Field {
    /// A field that holds `text`, the caret at its end.
    fn new(text: &str) -> Field {
        Field {
            buffer: EditBuffer::new(text),
            map: CompositionMap::default(),
        }
    }

    fn with_max_len(text: &str, max_len: usize) -> Field {
        Field {
            buffer: EditBuffer::new(text).with_max_len(max_len),
            map: CompositionMap::default(),
        }
    }

    /// The edits, in order, as `App::ime_edit` applies them to the focused field.
    fn apply(&mut self, edits: Edits) {
        for edit in edits.into_iter().flatten() {
            match edit {
                ImeEdit::Commit { text, cursor } => self.buffer.commit_text(&text, cursor),
                ImeEdit::Compose { text, cursor } => self.buffer.set_composing_text(&text, cursor),
                ImeEdit::ComposeRegion { start, end } => {
                    self.buffer.set_composing_region_utf16(start, end);
                }
                ImeEdit::FinishComposing => self.buffer.finish_composing(),
                ImeEdit::SetSelection { start, end } => self.buffer.set_selection_utf16(start, end),
                ImeEdit::BeginBatch | ImeEdit::EndBatch => {}
                other => panic!("an edit the store never makes: {other:?}"),
            }
        }
    }

    /// The edits of a call about the composition alone.
    fn compose(&mut self, edits: Edits) {
        self.apply(edits);
        self.map.follow(self.buffer.composing_utf16());
    }

    /// The three steps of a call that changes the text.
    fn write(&mut self, edit: TextEdit) -> TextChange {
        self.apply(edit.edits);
        let finished = self.map.finish(edit.open, self.len());
        self.compose(finished.edits);
        finished.change
    }

    fn len(&self) -> usize {
        self.buffer.len_utf16()
    }

    fn set_text(&mut self, start: i32, end: i32, text: &str) -> TextChange {
        let edit = self
            .map
            .set_text(WRITE, writable(self.len()), (start, end), &units(text))
            .expect("a good call");
        self.write(edit)
    }

    fn start(&mut self, start: usize, end: usize) {
        let edits = self.map.start(TextRange { start, end }, false);
        self.compose(edits.expect("no composition runs"));
    }

    fn update(&mut self, start: usize, end: usize) {
        let edits = self.map.update(Some(TextRange { start, end }));
        self.compose(edits);
    }

    fn end(&mut self) {
        let edits = self.map.end();
        self.compose(edits);
    }

    /// The text, the selection and the composing range.
    fn state(&self) -> (&str, (usize, usize), Option<(usize, usize)>) {
        (
            self.buffer.text(),
            self.buffer.selection_utf16(),
            self.buffer.composing_utf16(),
        )
    }
}

/// Whether an edit of `edits` matches `pick`.
fn has(edits: &Edits, pick: fn(&ImeEdit) -> bool) -> bool {
    edits.iter().flatten().any(pick)
}

#[test]
fn settext_inside_a_composition_is_compose() {
    let mut map = CompositionMap::default();
    map.start(TextRange { start: 2, end: 4 }, false);
    let edit = map.set_text(WRITE, writable(6), (2, 4), &units("ka"));
    let edits = edit.expect("a good call").edits;
    assert!(has(
        &edits,
        |e| matches!(e, ImeEdit::Compose { text, .. } if text == "ka")
    ));
    assert!(!has(&edits, |e| matches!(e, ImeEdit::Commit { .. })));
}

#[test]
fn settext_outside_is_commit() {
    let map = CompositionMap::default();
    let edit = map.set_text(WRITE, writable(6), (2, 4), &units("ka"));
    let edits = edit.expect("a good call").edits;
    assert!(has(
        &edits,
        |e| matches!(e, ImeEdit::Commit { text, .. } if text == "ka")
    ));
    assert!(!has(&edits, |e| matches!(e, ImeEdit::Compose { .. })));
}

#[test]
fn a_romaji_composition_composes_and_commits() {
    let mut field = Field::new("ab");
    field.start(2, 2);
    field.set_text(2, 2, "k");
    field.update(2, 3);
    assert_eq!(field.state(), ("abk", (3, 3), Some((2, 3))));
    field.set_text(2, 3, "\u{304b}");
    assert_eq!(field.state(), ("ab\u{304b}", (3, 3), Some((2, 3))));
    field.end();
    assert_eq!(field.state(), ("ab\u{304b}", (3, 3), None));
    field.set_text(3, 3, "!");
    assert_eq!(field.state(), ("ab\u{304b}!", (4, 4), None));
}

#[test]
fn a_composition_starts_away_from_the_caret() {
    // The caret is at the end; the empty composing range is at the start.
    let mut field = Field::new("xyz");
    field.start(0, 0);
    field.set_text(0, 0, "a");
    assert_eq!(field.state(), ("axyz", (1, 1), Some((0, 1))));
}

#[test]
fn reconversion_marks_the_text_it_covers() {
    let mut field = Field::new("one two");
    field.start(4, 7);
    assert_eq!(field.state(), ("one two", (7, 7), Some((4, 7))));
    field.set_text(4, 7, "2");
    assert_eq!(field.state(), ("one 2", (5, 5), Some((4, 5))));
}

#[test]
fn a_partial_settext_keeps_the_rest_composing() {
    let mut field = Field::new("");
    field.start(0, 0);
    field.set_text(0, 0, "abcd");
    field.set_text(1, 3, "X");
    assert_eq!(field.state(), ("aXd", (2, 2), Some((0, 3))));
}

#[test]
fn an_edit_before_the_composition_moves_it() {
    let mut field = Field::new("12");
    field.start(2, 2);
    field.set_text(2, 2, "ab");
    field.set_text(0, 1, "999");
    assert_eq!(field.state(), ("9992ab", (3, 3), Some((4, 6))));
    field.set_text(4, 6, "c");
    assert_eq!(
        field.state().0,
        "9992c",
        "the moved range is the one replaced"
    );
}

#[test]
fn an_edit_after_the_composition_leaves_it() {
    let mut field = Field::new("12");
    field.start(0, 0);
    field.set_text(0, 0, "ab");
    field.set_text(3, 4, "");
    assert_eq!(field.state(), ("ab1", (3, 3), Some((0, 2))));
}

#[test]
fn an_edit_beside_the_composition_stays_outside() {
    let mut field = Field::new("12");
    field.start(1, 1);
    field.set_text(1, 1, "ab");
    field.set_text(0, 1, "X");
    assert_eq!(field.state(), ("Xab2", (1, 1), Some((1, 3))));
    field.set_text(3, 4, "Y");
    assert_eq!(field.state(), ("XabY", (4, 4), Some((1, 3))));
}

#[test]
fn an_insert_at_an_end_joins_the_composition() {
    let mut field = Field::new("12");
    field.start(1, 1);
    field.set_text(1, 1, "ab");
    field.set_text(3, 3, "c");
    assert_eq!(field.state(), ("1abc2", (4, 4), Some((1, 4))));
    field.set_text(1, 1, "_");
    assert_eq!(field.state(), ("1_abc2", (2, 2), Some((1, 5))));
}

#[test]
fn an_edit_over_an_end_joins_the_composition() {
    let mut field = Field::new("12");
    field.start(2, 2);
    field.set_text(2, 2, "ab");
    field.set_text(1, 3, "X");
    assert_eq!(field.state(), ("1Xb", (2, 2), Some((1, 3))));
}

#[test]
fn an_empty_settext_deletes_the_range() {
    let mut field = Field::new("hello");
    let change = field.set_text(1, 4, "");
    assert_eq!(field.state(), ("ho", (1, 1), None));
    assert!(
        change
            == TextChange {
                start: 1,
                old_end: 4,
                new_end: 1
            }
    );
}

#[test]
fn deleting_the_composition_keeps_its_place() {
    let mut field = Field::new("12");
    field.start(1, 1);
    field.set_text(1, 1, "a");
    field.set_text(1, 2, "");
    assert_eq!(field.state(), ("12", (1, 1), None));
    field.set_text(1, 1, "b");
    assert_eq!(field.state(), ("1b2", (2, 2), Some((1, 2))), "it goes on");
}

#[test]
fn the_map_follows_the_fields_own_range() {
    // The field cut the text to its limit: the composing range is shorter than was asked, so
    // an edit right after it is outside the composition.
    let mut field = Field::with_max_len("12", 4);
    field.start(1, 1);
    field.set_text(1, 1, "abcdef");
    assert_eq!(field.state(), ("1ab2", (3, 3), Some((1, 3))));
    field.set_text(3, 4, "Y");
    assert_eq!(field.state(), ("1abY", (4, 4), Some((1, 3))));
}

#[test]
fn a_cut_commit_leaves_the_mark_in_place() {
    // The field is full, or has room for a part: the composing text is marked where it is, and
    // the text service hears what went in.
    for (max_len, text, composing, inserted) in [(4, "1ab2", (1, 3), 0), (5, "91ab2", (2, 4), 1)] {
        let mut field = Field::with_max_len("12", max_len);
        field.start(1, 1);
        field.set_text(1, 1, "ab");
        assert_eq!(field.state(), ("1ab2", (3, 3), Some((1, 3))));
        let change = field.set_text(0, 0, "99");
        assert_eq!((field.state().0, field.state().2), (text, Some(composing)));
        assert!(
            change.inserted()
                == TextRange {
                    start: 0,
                    end: inserted
                }
        );
        field.set_text(composing.0 as i32, composing.1 as i32, "c");
        let replaced = text.replace("ab", "c");
        assert_eq!(field.state().0, replaced, "and it is the one replaced");
    }
}

#[test]
fn a_cut_compose_reports_what_went_in() {
    let mut field = Field::with_max_len("12", 4);
    field.start(1, 1);
    let change = field.set_text(1, 1, "abcdef");
    assert!(change.inserted() == TextRange { start: 1, end: 3 });
}

#[test]
fn an_edit_and_its_mark_are_one_batch() {
    let mut map = CompositionMap::default();
    map.start(TextRange { start: 1, end: 3 }, false);
    let edit = map.set_text(WRITE, writable(4), (0, 0), &units("99"));
    let edit = edit.expect("a good call");
    let ends = |edits: &Edits| has(edits, |e| matches!(e, ImeEdit::EndBatch));
    assert!(matches!(
        edit.edits.first(),
        Some(Some(ImeEdit::BeginBatch))
    ));
    assert!(!ends(&edit.edits), "the batch is open for the mark");
    let finished = map.finish(edit.open, 6).edits;
    let mut finished = finished.iter().flatten();
    assert!(matches!(
        finished.next(),
        Some(ImeEdit::ComposeRegion { start: 3, end: 5 })
    ));
    assert!(matches!(finished.next(), Some(ImeEdit::EndBatch)));
}

#[test]
fn a_read_only_field_refuses_edits() {
    let mut map = CompositionMap::default();
    let field = FieldState {
        len: 3,
        read_only: true,
    };
    let selection = TextRange { start: 1, end: 2 };
    let set = map.set_text(WRITE, field, (1, 2), &units("x"));
    assert!(set.err() == Some(StoreError::ReadOnly));
    for flags in [0, 1] {
        let inserted = map.insert_at_selection(WRITE, field, flags, selection, &units("x"));
        assert!(inserted.err() == Some(StoreError::ReadOnly));
    }
    assert!(map.start(selection, true).is_none(), "and a composition");
    assert!(map.start(selection, false).is_some(), "none was begun");
    // It answers where a text would go.
    assert!(
        map.insert_at_selection(WRITE, field, 2, selection, &[])
            .is_ok()
    );
}

#[test]
fn inserting_at_the_selection_replaces_it() {
    let mut field = Field::new("abc");
    let selection = TextRange { start: 1, end: 2 };
    let inserted = field
        .map
        .insert_at_selection(WRITE, writable(3), 0, selection, &units("XY"))
        .expect("a good call");
    let Insertion::Edit(edit) = inserted else {
        panic!("not a query");
    };
    let change = field.write(edit);
    assert!(change.inserted() == TextRange { start: 1, end: 3 });
    assert_eq!(field.state(), ("aXYc", (3, 3), None));
}

#[test]
fn a_query_inserts_nothing() {
    let map = CompositionMap::default();
    let selection = TextRange { start: 1, end: 2 };
    let asked = map.insert_at_selection(Some(Lock::Read), writable(3), 2, selection, &units("XY"));
    let asked = asked.expect("a query needs a read lock only");
    assert!(matches!(asked, Insertion::Query(range) if range == selection));
}

#[test]
fn unknown_insert_flags_are_refused() {
    let map = CompositionMap::default();
    let selection = TextRange { start: 0, end: 0 };
    for flags in [3, 4, 8, u32::MAX] {
        let refused = map.insert_at_selection(WRITE, writable(3), flags, selection, &units("x"));
        assert!(refused.err() == Some(StoreError::BadArgument));
    }
    // TS_IAS_NOQUERY inserts.
    assert!(
        map.insert_at_selection(WRITE, writable(3), 1, selection, &units("x"))
            .is_ok()
    );
}

#[test]
fn writing_needs_a_write_lock() {
    let map = CompositionMap::default();
    let selection = TextRange { start: 0, end: 0 };
    for lock in [None, Some(Lock::Read)] {
        let set = map.set_text(lock, writable(0), (0, 0), &units("x"));
        assert!(set.err() == Some(StoreError::NoLock));
        let inserted = map.insert_at_selection(lock, writable(3), 0, selection, &units("x"));
        assert!(inserted.err() == Some(StoreError::NoLock));
        assert!(set_selection(lock, 1, (0, 0), 0, 0).err() == Some(StoreError::NoLock));
    }
    let asked = map.insert_at_selection(None, writable(3), 2, selection, &[]);
    assert!(asked.err() == Some(StoreError::NoLock));
}

#[test]
fn a_bad_settext_changes_nothing() {
    let mut map = CompositionMap::default();
    map.start(TextRange { start: 1, end: 2 }, false);
    let refuse = |ends, text: &[u16], error| {
        assert!(map.set_text(WRITE, writable(3), ends, text).err() == Some(error));
    };
    refuse((2, 1), &units("x"), StoreError::BadPosition);
    refuse((0, 4), &units("x"), StoreError::BadPosition);
    refuse((1, 2), &[0xD800], StoreError::BadArgument);
    let long = vec![0x61; framebind_host::utf16::MAX_TEXT_UNITS + 1];
    refuse((1, 2), &long, StoreError::BadArgument);
    // The composing range stands.
    let edit = map.set_text(WRITE, writable(3), (1, 2), &units("y"));
    let edits = edit.expect("a good call").edits;
    assert!(has(&edits, |e| matches!(e, ImeEdit::Compose { .. })));
}

#[test]
fn a_selection_keeps_its_moving_end() {
    let select = |active_end| set_selection(WRITE, 1, (1, 4), active_end, 5);
    // TS_AE_NONE and TS_AE_END: the caret is at the end.
    for active_end in [0, 2] {
        assert!(select(active_end) == Ok(ImeEdit::SetSelection { start: 1, end: 4 }));
    }
    // TS_AE_START.
    assert!(select(1) == Ok(ImeEdit::SetSelection { start: 4, end: 1 }));
}

#[test]
fn a_bad_selection_is_refused() {
    let select = |count, ends, active_end| set_selection(WRITE, count, ends, active_end, 5);
    for (count, active_end) in [(0, 0), (2, 0), (1, 3), (1, -1)] {
        assert!(select(count, (1, 4), active_end) == Err(StoreError::BadArgument));
    }
    assert!(select(1, (1, 6), 0) == Err(StoreError::BadPosition));
}

#[test]
fn a_second_composition_is_refused() {
    let mut map = CompositionMap::default();
    let range = TextRange { start: 0, end: 1 };
    assert!(map.start(range, false).is_some());
    assert!(
        map.start(range, false).is_none(),
        "a field has one composing range"
    );
    map.end();
    assert!(map.start(range, false).is_some());
}

#[test]
fn an_update_with_no_composition_does_nothing() {
    let mut map = CompositionMap::default();
    let update = map.update(Some(TextRange { start: 0, end: 1 }));
    assert_eq!(update.iter().flatten().count(), 0);
    assert_eq!(map.end().iter().flatten().count(), 0);
    map.start(TextRange { start: 0, end: 1 }, false);
    let unchanged = map.update(None);
    assert_eq!(unchanged.iter().flatten().count(), 0);
}

#[test]
fn a_new_field_has_no_composition() {
    let mut map = CompositionMap::default();
    map.start(TextRange { start: 0, end: 1 }, false);
    map.forget();
    assert!(map.start(TextRange { start: 0, end: 0 }, false).is_some());
}

#[test]
fn a_text_edit_prints_no_text() {
    let mut map = CompositionMap::default();
    let edit = map.set_text(WRITE, writable(0), (0, 0), &units("hunter2"));
    let edit = edit.expect("a good call");
    let mut shown = format!("{edit:?}");
    let finished = map.finish(edit.open, 7);
    shown += &format!("{finished:?} {:?}", finished.change);
    assert!(
        !shown.contains("hunter2") && !shown.contains('7'),
        "{shown}"
    );
}
