//! Turns the text store's edits into keyboard edits.
//!
//! The app has one composing range and replaces it as a whole, while a text service may replace any
//! range. Text over the composing range therefore becomes a compose. Text anywhere else is
//! committed over a selection, and the rest of the composing range is marked again.
//!
//! A field may take less text than it is given, so the new composing range is known only
//! afterwards. One change of the text takes these steps, and nothing else may change the text
//! between them:
//!
//! 1. [`CompositionMap::set_text`] or [`CompositionMap::insert_at_selection`]. The edits go to the
//!    app and leave a batch open.
//! 2. [`CompositionMap::finish`] with the field's new length, and [`CompositionMap::wrote`] with
//!    its caret. The edits of `finish` mark the composing range and end the batch.
//! 3. [`CompositionMap::follow`] with the field's own composing range, which can differ from the
//!    one asked for.

use framebind_core::ImeEdit;
use framebind_host::utf16::decode_utf16;

use super::lock::Lock;
use super::{FieldState, StoreError, TextChange, TextRange};

/// Most edits of one step: begin a batch, end the composition, select, write.
const MAX_EDITS: usize = 4;

/// `InsertTextAtSelection`'s flags. `TS_IAS_NOQUERY`: the caller does not want the range.
const TS_IAS_NOQUERY: u32 = 0x1;
const TS_IAS_QUERYONLY: u32 = 0x2;

/// `TsActiveSelEnd`: which end of a selection moves.
const TS_AE_NONE: i32 = 0;
const TS_AE_START: i32 = 1;
const TS_AE_END: i32 = 2;

/// `ImeEdit`'s `cursor`: right after the text.
const AFTER_THE_TEXT: i32 = 1;

/// The edits of one step, in order. Empty places are skipped.
pub(crate) type Edits = [Option<ImeEdit>; MAX_EDITS];

const NO_EDITS: Edits = [const { None }; MAX_EDITS];

/// An accepted edit.
#[derive(Debug)]
pub(crate) struct TextEdit {
    /// These leave a batch open.
    pub(crate) edits: Edits,
    pub(crate) open: OpenEdit,
}

/// An edit whose batch is open.
#[derive(Debug)]
#[must_use = "its batch stays open until `CompositionMap::finish`"]
pub(crate) struct OpenEdit {
    range: TextRange,
    field: FieldState,
    /// The text goes in as the composing text, so the field marks it itself.
    composes: bool,
}

#[derive(Debug)]
pub(crate) struct FinishedEdit {
    /// Mark the composing range again and end the batch.
    pub(crate) edits: Edits,
    /// What the field took.
    pub(crate) change: TextChange,
}

#[derive(Debug)]
pub(crate) enum Insertion {
    /// The range the text would replace. Nothing is inserted.
    Query(TextRange),
    Edit(TextEdit),
}

/// The composing range of the text service, if it composes. It is empty when a composition starts
/// at the caret.
#[derive(Debug, Default)]
pub(crate) struct CompositionMap {
    composing: Option<TextRange>,
    /// The text that the text service wrote in this composition, the only text it may read in a
    /// field that allows no copy. This is a single run.
    written: Option<TextRange>,
}

impl CompositionMap {
    /// `OnStartComposition`. `None` refuses it: another composition runs, or the field is
    /// read-only.
    pub(crate) fn start(&mut self, range: TextRange, read_only: bool) -> Option<Edits> {
        if read_only || self.composing.is_some() {
            return None;
        }
        self.composing = Some(range);
        self.written = None;
        Some(one_edit(mark(range)))
    }

    /// `OnUpdateComposition`. `range` is `None` when it did not change.
    pub(crate) fn update(&mut self, range: Option<TextRange>) -> Edits {
        match (&mut self.composing, range) {
            (Some(composing), Some(range)) => {
                *composing = range;
                one_edit(mark(range))
            }
            _ => NO_EDITS,
        }
    }

    /// `OnEndComposition`. The composed text stays.
    pub(crate) fn end(&mut self) -> Edits {
        self.written = None;
        match self.composing.take() {
            Some(_) => one_edit(ImeEdit::FinishComposing),
            None => NO_EDITS,
        }
    }

    /// Forgets the composition without an edit.
    pub(crate) fn forget(&mut self) {
        self.composing = None;
        self.written = None;
    }

    /// Records a finished edit as the text service's own while a composition runs. `caret` is the
    /// field's, or `None` when the field is no longer served. If the caret is not right after the
    /// text, the field put the text somewhere else than asked, so nothing counts as written.
    pub(crate) fn wrote(&mut self, change: TextChange, caret: Option<usize>) {
        if self.composing.is_none() || caret != Some(change.new_end) {
            self.written = None;
            return;
        }
        let written = self.written.filter(|run| run.start < run.end);
        self.written = Some(written.map_or(change.inserted(), |run| after_change(run, change)));
    }

    /// The text changed in another way, so nothing in it counts as the text service's.
    pub(crate) fn forget_written(&mut self) {
        self.written = None;
    }

    /// Whether the text service wrote the unit at `offset` in this composition.
    pub(crate) fn has_written(&self, offset: usize) -> bool {
        self.written
            .is_some_and(|run| (run.start..run.end).contains(&offset))
    }

    pub(crate) fn is_composing(&self) -> bool {
        self.composing.is_some()
    }

    /// Takes over the field's composing range. A field marks no empty range, so `None` leaves the
    /// range as it is.
    pub(crate) fn follow(&mut self, field: Option<(usize, usize)>) {
        if let (Some(composing), Some((start, end))) = (&mut self.composing, field) {
            *composing = TextRange { start, end };
        }
    }

    /// `SetText`. The text is decoded last, so a refused call makes no copy of it.
    pub(crate) fn set_text(
        &self,
        lock: Option<Lock>,
        field: FieldState,
        ends: (i32, i32),
        text: &[u16],
    ) -> Result<TextEdit, StoreError> {
        check_write(lock, field)?;
        let range = TextRange::checked(ends.0, ends.1, field.len)?;
        self.replace(field, range, text)
    }

    /// `InsertTextAtSelection`. With `TS_IAS_QUERYONLY` nothing is inserted: a read lock is enough,
    /// and a read-only field answers too.
    pub(crate) fn insert_at_selection(
        &self,
        lock: Option<Lock>,
        field: FieldState,
        flags: u32,
        selection: TextRange,
        text: &[u16],
    ) -> Result<Insertion, StoreError> {
        match flags {
            0 | TS_IAS_NOQUERY => {
                check_write(lock, field)?;
                self.replace(field, selection, text).map(Insertion::Edit)
            }
            TS_IAS_QUERYONLY if lock.is_some() => Ok(Insertion::Query(selection)),
            TS_IAS_QUERYONLY => Err(StoreError::NoLock),
            _ => Err(StoreError::BadArgument),
        }
    }

    /// The edits that replace `range` with `text`.
    fn replace(
        &self,
        field: FieldState,
        range: TextRange,
        text: &[u16],
    ) -> Result<TextEdit, StoreError> {
        let text = decode_utf16(text).ok_or(StoreError::BadArgument)?;
        // Without a marked range a compose replaces the selection, and the field marks no empty
        // composing range. A commit always replaces the selection.
        let select = ImeEdit::SetSelection {
            start: range.start,
            end: range.end,
        };
        let cursor = AFTER_THE_TEXT;
        let composes = self.composing == Some(range);
        let (finish, write) = if composes {
            (None, ImeEdit::Compose { text, cursor })
        } else {
            // A commit would replace the composing range, so that ends first.
            let finish = self.composing.map(|_| ImeEdit::FinishComposing);
            (finish, ImeEdit::Commit { text, cursor })
        };
        Ok(TextEdit {
            edits: [Some(ImeEdit::BeginBatch), finish, Some(select), Some(write)],
            open: OpenEdit {
                range,
                field,
                composes,
            },
        })
    }

    /// Ends an edit. `len` is the text's length after it.
    pub(crate) fn finish(&mut self, open: OpenEdit, len: usize) -> FinishedEdit {
        let OpenEdit {
            range,
            field,
            composes,
        } = open;
        let change = TextChange {
            start: range.start,
            old_end: range.end,
            new_end: (range.end + len).saturating_sub(field.len).max(range.start),
        };
        let mut edits = NO_EDITS;
        if let Some(composing) = &mut self.composing {
            *composing = after_change(*composing, change);
            edits[0] = (!composes).then(|| mark(*composing));
        }
        edits[1] = Some(ImeEdit::EndBatch);
        FinishedEdit { edits, change }
    }
}

/// Whether the text of `field` may be changed under `lock`.
fn check_write(lock: Option<Lock>, field: FieldState) -> Result<(), StoreError> {
    if !lock.is_some_and(Lock::can_write) {
        Err(StoreError::NoLock)
    } else if field.read_only {
        Err(StoreError::ReadOnly)
    } else {
        Ok(())
    }
}

/// `SetSelection`. A field has one selection.
pub(crate) fn set_selection(
    lock: Option<Lock>,
    count: u32,
    ends: (i32, i32),
    active_end: i32,
    len: usize,
) -> Result<ImeEdit, StoreError> {
    if !lock.is_some_and(Lock::can_write) {
        return Err(StoreError::NoLock);
    }
    if count != 1 {
        return Err(StoreError::BadArgument);
    }
    let TextRange { start, end } = TextRange::checked(ends.0, ends.1, len)?;
    // `ImeEdit::SetSelection` takes the fixed end first.
    match active_end {
        TS_AE_NONE | TS_AE_END => Ok(ImeEdit::SetSelection { start, end }),
        TS_AE_START => Ok(ImeEdit::SetSelection {
            start: end,
            end: start,
        }),
        _ => Err(StoreError::BadArgument),
    }
}

fn one_edit(edit: ImeEdit) -> Edits {
    let mut edits = NO_EDITS;
    edits[0] = Some(edit);
    edits
}

/// A field cannot mark an empty range, so its mark is removed.
fn mark(range: TextRange) -> ImeEdit {
    if range.start == range.end {
        ImeEdit::FinishComposing
    } else {
        ImeEdit::ComposeRegion {
            start: range.start,
            end: range.end,
        }
    }
}

/// Where `composing` is after `change`. A change before it moves it. A change that overlaps it or
/// touches one of its ends becomes part of it, and the text service corrects that in its next
/// `OnUpdateComposition`.
fn after_change(composing: TextRange, change: TextChange) -> TextRange {
    let TextChange {
        start,
        old_end,
        new_end,
    } = change;
    let moved = |offset: usize| offset - old_end + new_end;
    if old_end <= composing.start && start < composing.start {
        return TextRange {
            start: moved(composing.start),
            end: moved(composing.end),
        };
    }
    if start >= composing.end && old_end > composing.end {
        return composing;
    }
    TextRange {
        start: composing.start.min(start),
        end: moved(composing.end.max(old_end)),
    }
}
