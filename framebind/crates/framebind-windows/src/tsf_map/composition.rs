//! The store's editing calls as keyboard edits, with the composing range the text service named.
//!
//! The app keeps one composing range and replaces it whole (`ImeEdit::Compose`); a text service
//! replaces any range at any time, the composing one or a part of it. So a call becomes a short
//! list of edits in a batch: over the composing range it is a compose, anywhere else the text is
//! committed over a selection and what is left of the composing range is marked again.
//!
//! A field may take less than it is given (its limit), so what is left of the composing range is
//! known only after the text is in. A call that changes the text is three steps of the shell,
//! with nothing between them that can change the text:
//!
//! 1. [`CompositionMap::set_text`] or [`CompositionMap::insert_at_selection`], and the
//!    [`TextEdit`]'s edits to `App::ime_edit`, which leave a batch open;
//! 2. [`CompositionMap::finish`] with the length the field has then, and its edits, which mark
//!    the composing range again and end the batch; its [`TextChange`] is what the text service
//!    and the lock book ([`super::lock::LockBook::service_changed`]) are told;
//! 3. [`CompositionMap::follow`] with the field's own composing range, which differs where the
//!    field rounded what was asked.
//!
//! Between the first two the shell tells [`CompositionMap::wrote`] where the caret went, so the map
//! knows which part of the field's text the text service wrote itself.

use framebind_core::ImeEdit;
use framebind_host::utf16::decode_utf16;

use super::lock::Lock;
use super::{FieldState, StoreError, TextChange, TextRange};

/// The most edits one step becomes: a batch's begin, the end of the composition, the selection
/// and the text.
const MAX_EDITS: usize = 4;

/// `InsertTextAtSelection`'s flags. `TS_IAS_NOQUERY` says the caller does not want the range.
const TS_IAS_NOQUERY: u32 = 0x1;
const TS_IAS_QUERYONLY: u32 = 0x2;

/// `SetSelection`'s `TsActiveSelEnd`: which end of the selection moves.
const TS_AE_NONE: i32 = 0;
const TS_AE_START: i32 = 1;
const TS_AE_END: i32 = 2;

/// Where the caret goes after an edit: right after its text (`ImeEdit`'s `cursor`).
const AFTER_THE_TEXT: i32 = 1;

/// The edits of one step, in order; the empty places count for nothing.
pub(crate) type Edits = [Option<ImeEdit>; MAX_EDITS];

const NO_EDITS: Edits = [const { None }; MAX_EDITS];

/// One accepted `SetText` or `InsertTextAtSelection`. The `Debug` of its parts prints no text.
#[derive(Debug)]
pub(crate) struct TextEdit {
    /// The edits that put the text in. They leave a batch open.
    pub(crate) edits: Edits,
    pub(crate) open: OpenEdit,
}

/// An edit whose batch is open, for [`CompositionMap::finish`].
#[derive(Debug)]
#[must_use = "its batch stays open until `CompositionMap::finish`"]
pub(crate) struct OpenEdit {
    range: TextRange,
    field: FieldState,
    /// The text went in as the composing text, so the field marked it itself.
    composes: bool,
}

/// A finished edit.
#[derive(Debug)]
pub(crate) struct FinishedEdit {
    /// The edits that mark the composing range again and end the batch.
    pub(crate) edits: Edits,
    /// What the field took.
    pub(crate) change: TextChange,
}

/// One accepted `InsertTextAtSelection`.
#[derive(Debug)]
pub(crate) enum Insertion {
    /// A query: the range the text would replace. Nothing is inserted.
    Query(TextRange),
    /// An edit. Where its text went is [`TextChange::inserted`] of the finished edit.
    Edit(TextEdit),
}

/// The composing range of the text service's composition, if one runs (module docs). It may be
/// empty: a composition starts at the caret with no text.
#[derive(Debug, Default)]
pub(crate) struct CompositionMap {
    composing: Option<TextRange>,
    /// A run of the field's text that the text service wrote in this composition: all it may read
    /// of a field that allows no copy. One run only: a write apart from it is not in it.
    written: Option<TextRange>,
}

impl CompositionMap {
    /// `OnStartComposition` over `range`: marks it as composing. `None` refuses the composition
    /// (`pfOk` false) while another runs, since a field has one composing range, and in a
    /// `read_only` field, which marks none.
    pub(crate) fn start(&mut self, range: TextRange, read_only: bool) -> Option<Edits> {
        if read_only || self.composing.is_some() {
            return None;
        }
        self.composing = Some(range);
        self.written = None;
        Some(one_edit(mark(range)))
    }

    /// `OnUpdateComposition` with its new range, or `None` for one that did not change. Without a
    /// composition it does nothing.
    pub(crate) fn update(&mut self, range: Option<TextRange>) -> Edits {
        match (&mut self.composing, range) {
            (Some(composing), Some(range)) => {
                *composing = range;
                one_edit(mark(range))
            }
            _ => NO_EDITS,
        }
    }

    /// `OnEndComposition`: the composed text stays. Without a composition it does nothing.
    pub(crate) fn end(&mut self) -> Edits {
        self.written = None;
        match self.composing.take() {
            Some(_) => one_edit(ImeEdit::FinishComposing),
            None => NO_EDITS,
        }
    }

    /// Forgets the composition with no edit: the focus moved to another field, or the app
    /// started its input again.
    pub(crate) fn forget(&mut self) {
        self.composing = None;
        self.written = None;
    }

    /// Notes `change`, an edit of the text service's just finished, as written by it while a
    /// composition runs. `caret` is the field's after the text went in, `None` when the field is
    /// not served any more. It is right after the text: elsewhere, the field put the text at
    /// another place than asked (it rounds an offset inside a character), so what was written is
    /// not known and nothing counts as written.
    pub(crate) fn wrote(&mut self, change: TextChange, caret: Option<usize>) {
        if self.composing.is_none() || caret != Some(change.new_end) {
            self.written = None;
            return;
        }
        let written = self.written.filter(|run| run.start < run.end);
        self.written = Some(written.map_or(change.inserted(), |run| after_change(run, change)));
    }

    /// The text changed other than by the text service: nothing in it counts as written by it.
    pub(crate) fn forget_written(&mut self) {
        self.written = None;
    }

    /// Whether the text service wrote the unit at `offset` in the composition that runs.
    pub(crate) fn has_written(&self, offset: usize) -> bool {
        self.written
            .is_some_and(|run| (run.start..run.end).contains(&offset))
    }

    /// Whether a composition of the text service's runs.
    pub(crate) fn is_composing(&self) -> bool {
        self.composing.is_some()
    }

    /// The field's own composing range after the edits (`App::ime_selection`). A field with none
    /// leaves the range as it is: an empty one is a composition with no text, which the field
    /// does not mark.
    pub(crate) fn follow(&mut self, field: Option<(usize, usize)>) {
        if let (Some(composing), Some((start, end))) = (&mut self.composing, field) {
            *composing = TextRange { start, end };
        }
    }

    /// `SetText` of `text` over `ends` (`acpStart`, `acpEnd`) in `field`, under `lock`. The text
    /// is decoded last, so a refused call makes no copy of it.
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

    /// `InsertTextAtSelection` of `text` over `selection`, the own one of `field`, with `flags`
    /// and under `lock`. With `TS_IAS_QUERYONLY` nothing is inserted, `text` is not read, a read
    /// lock is enough and a read-only field answers too.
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

    /// The edits that replace `range` with `text` (module docs).
    fn replace(
        &self,
        field: FieldState,
        range: TextRange,
        text: &[u16],
    ) -> Result<TextEdit, StoreError> {
        let text = decode_utf16(text).ok_or(StoreError::BadArgument)?;
        // A compose replaces the selection while the field marks no range, which is so for an
        // empty composing range, and a commit always does.
        let select = ImeEdit::SetSelection {
            start: range.start,
            end: range.end,
        };
        let cursor = AFTER_THE_TEXT;
        let composes = self.composing == Some(range);
        let (finish, write) = if composes {
            (None, ImeEdit::Compose { text, cursor })
        } else {
            // A commit would replace the composing range, so it ends first.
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

    /// The second step of an edit: the field took it, and its text is `len` units long now.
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

/// Whether a call under `lock` may change the text of `field`.
fn check_write(lock: Option<Lock>, field: FieldState) -> Result<(), StoreError> {
    if !lock.is_some_and(Lock::can_write) {
        Err(StoreError::NoLock)
    } else if field.read_only {
        Err(StoreError::ReadOnly)
    } else {
        Ok(())
    }
}

/// `SetSelection` with `count` selections, the first of them over `ends` with the moving end
/// `active_end`, in a text of `len` units and under `lock`. A field has one selection.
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

/// The edit that makes `range` the field's composing range, which an empty one is not.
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

/// Where `composing` is after `change`. A change before it moves it, one after it leaves it, and
/// one that reaches into it, or inserts at one of its ends, becomes part of it. The text service
/// names the range it wants in the `OnUpdateComposition` that follows.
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
