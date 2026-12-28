//! The text store's methods (`ITextStoreACP`, `ITfContextOwnerCompositionSink`) as functions of the
//! app's core and the store's bookkeeping. They take plain numbers, so they are tested on any
//! machine.
//!
//! **The served field** is the focused field, unless it is a secret or still waits for its context.
//! Without one the store holds an empty, read-only text with no place on the screen.
//!
//! **The focus can move inside an edit**, since each step runs the app's code. The remaining steps
//! are then dropped and the answer says that nothing went in, so a text service learns nothing
//! about the new field.
//!
//! **A field that allows no copy** (`InputConfig::copy_allowed`) shows a text service only what
//! that service itself wrote in the running composition, and a bullet for every other unit. The
//! composing range alone would not do as the test, since a text service can start a composition
//! over any text. Character boxes would hint at the text through their widths, so every range
//! answers with the box of the whole text and every point with the end of the selection. This
//! limits what the store answers. A text service is a library in the app's process, and nothing
//! here keeps it from reading the app's memory.

use std::fmt;

use framebind_core::image::Zeroizing;
use framebind_core::{ElementId, ImeSelection, ImeText, InputConfig};
use framebind_host::host::HostCore;

use super::store::TextStore;
use crate::messages::ScreenPoint;
use crate::tsf_map::composition::{Edits, Insertion, TextEdit, set_selection as selection_edit};
use crate::tsf_map::lock::{Lock, LockAnswer, Notices};
use crate::tsf_map::{FieldState, S_OK, StoreError, TextChange, TextRange};

/// Most UTF-16 units one `GetText` copies. It may return less than asked for, and the caller goes
/// on from there.
pub(crate) const MAX_TEXT_READ_UNITS: usize = 4_096;

const BULLET: u16 = 0x2022;

/// `TS_STATUS`'s flags, from `textstor.h`.
const TS_SD_READONLY: u32 = 0x1;
const TS_SD_TKBAUTOCORRECTENABLE: u32 = 0x8;
const TS_SD_TKBPREDICTIONENABLE: u32 = 0x10;
const TS_SS_NOHIDDENTEXT: u32 = 0x8;

/// `GetSelection`'s index for the default selection.
const TS_DEFAULT_SELECTION: u32 = u32::MAX;

/// `TsActiveSelEnd`: the end of the selection moves.
pub(crate) const TS_AE_END: i32 = 2;

struct ServedField {
    config: InputConfig,
    selection: ImeSelection,
    len: usize,
}

/// The field the store serves now.
fn served_field(core: &HostCore, store: &TextStore) -> Option<ServedField> {
    if !store.serves_field() {
        return None;
    }
    let app = core.app();
    let config = app
        .input_config()
        .filter(|config| !config.kind.holds_secret(false))?;
    let (selection, len) = app.ime_selection()?;
    Some(ServedField {
        config,
        selection,
        len,
    })
}

/// Without a field, an empty text that takes no edit.
fn field_state(field: Option<&ServedField>) -> FieldState {
    field.map_or(
        FieldState {
            len: 0,
            read_only: true,
        },
        |field| FieldState {
            len: field.len,
            read_only: field.config.read_only,
        },
    )
}

/// The selection with its lower end first. Without a field, a caret at 0.
fn selected_range(field: Option<&ServedField>) -> TextRange {
    let (start, end) = field.map_or((0, 0), |field| (field.selection.start, field.selection.end));
    TextRange {
        start: start.min(end),
        end: start.max(end),
    }
}

/// In UTF-16 units, 0 without a field.
pub(crate) fn field_len(core: &HostCore, store: &TextStore) -> usize {
    served_field(core, store).map_or(0, |field| field.len)
}

/// Reads need a lock.
fn check_read(store: &TextStore) -> Result<(), StoreError> {
    match store.locks.held() {
        Some(_) => Ok(()),
        None => Err(StoreError::NoLock),
    }
}

/// `TS_STATUS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Status {
    pub(crate) dynamic: u32,
    pub(crate) fixed: u32,
}

/// `GetStatus`, which needs no lock.
pub(crate) fn status(core: &HostCore, store: &TextStore) -> Status {
    let dynamic = match served_field(core, store) {
        None => TS_SD_READONLY,
        Some(field) => {
            let read_only = if field.config.read_only {
                TS_SD_READONLY
            } else {
                0
            };
            let suggestions = if field.config.suggestions {
                TS_SD_TKBAUTOCORRECTENABLE | TS_SD_TKBPREDICTIONENABLE
            } else {
                0
            };
            read_only | suggestions
        }
    };
    Status {
        dynamic,
        fixed: TS_SS_NOHIDDENTEXT,
    }
}

/// `TS_SELECTION_ACP`. `Debug` prints no offset.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) range: TextRange,
    pub(crate) active_end: i32,
}

impl fmt::Debug for Selection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Selection").finish_non_exhaustive()
    }
}

/// `GetSelection`. The field has only the default selection. The app does not tell which end of it
/// moves, so this always answers the end.
pub(crate) fn selection(
    core: &HostCore,
    store: &TextStore,
    index: u32,
    count: u32,
) -> Result<Option<Selection>, StoreError> {
    check_read(store)?;
    if count == 0 || !(index == 0 || index == TS_DEFAULT_SELECTION) {
        return Ok(None);
    }
    Ok(Some(Selection {
        range: selected_range(served_field(core, store).as_ref()),
        active_end: TS_AE_END,
    }))
}

/// `GetEndACP`.
pub(crate) fn end(core: &HostCore, store: &TextStore) -> Result<usize, StoreError> {
    check_read(store)?;
    Ok(field_len(core, store))
}

/// What one `GetText` read. `next` is where the caller goes on. Without a buffer nothing is copied,
/// and `next` is where a full read would have ended.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextRead {
    pub(crate) copied: usize,
    pub(crate) next: usize,
}

impl fmt::Debug for TextRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextRead").finish_non_exhaustive()
    }
}

/// `GetText`. The end may be -1 for the end of the text.
pub(crate) fn text(
    core: &HostCore,
    store: &TextStore,
    ends: (i32, i32),
    into: &mut [u16],
) -> Result<TextRead, StoreError> {
    check_read(store)?;
    let field = served_field(core, store);
    let len = field.as_ref().map_or(0, |field| field.len);
    let end = match ends.1 {
        -1 => i32::try_from(len).unwrap_or(i32::MAX),
        end => end,
    };
    let range = TextRange::checked(ends.0, end, len)?;
    let mut want = (range.end - range.start).min(MAX_TEXT_READ_UNITS);
    if into.is_empty() {
        return Ok(TextRead {
            copied: 0,
            next: range.start + want,
        });
    }
    want = want.min(into.len());
    let Some(field) = field.filter(|_| want > 0) else {
        return Ok(TextRead {
            copied: 0,
            next: range.start,
        });
    };
    let into = &mut into[..want];
    let part = |start, end| {
        let text = core.app().ime_text(ImeText::Range { start, end });
        text.map(Zeroizing::new)
    };
    // The app rounds an offset inside a surrogate pair down to the pair. One unit more gets the
    // pair at the end whole. The pair at the start comes whole too, and its first half is skipped.
    let in_pair =
        part(range.start, range.start + 1).is_some_and(|text| text.encode_utf16().count() > 1);
    let text = part(range.start, range.start + want + 1);
    // Decided before a unit is written, so hidden text never reaches the caller's buffer.
    let shown = |offset: usize| {
        field.config.copy_allowed
            || (store.composition.has_written(offset)
                && field
                    .selection
                    .composing
                    .is_some_and(|(from, to)| (from..to).contains(&offset)))
    };
    let copied = text.as_deref().map_or(0, |text| {
        let units = text.encode_utf16().skip(usize::from(in_pair));
        copy_units(units, into, range.start, shown)
    });
    Ok(TextRead {
        copied,
        next: range.start + copied,
    })
}

/// Copies units while there is room, with a bullet for each that `shown` refuses. Returns how many.
fn copy_units(
    units: impl Iterator<Item = u16>,
    into: &mut [u16],
    start: usize,
    shown: impl Fn(usize) -> bool,
) -> usize {
    let mut copied = 0;
    for ((offset, place), unit) in (start..).zip(into.iter_mut()).zip(units) {
        *place = if shown(offset) { unit } else { BULLET };
        copied += 1;
    }
    copied
}

/// `SetSelection`. True when a frame is wanted.
pub(crate) fn set_selection(
    core: &mut HostCore,
    store: &mut TextStore,
    count: u32,
    ends: (i32, i32),
    active_end: i32,
) -> Result<bool, StoreError> {
    let len = field_len(core, store);
    let edit = selection_edit(store.locks.held(), count, ends, active_end, len)?;
    let wanted = core.ime_edit(edit);
    follow(core, store);
    Ok(wanted)
}

/// `SetText`. Returns what the field took and whether a frame is wanted.
pub(crate) fn set_text(
    core: &mut HostCore,
    store: &mut TextStore,
    ends: (i32, i32),
    text: &[u16],
) -> Result<(TextChange, bool), StoreError> {
    let field = field_state(served_field(core, store).as_ref());
    let edit = store
        .composition
        .set_text(store.locks.held(), field, ends, text)?;
    Ok(carry(core, store, edit))
}

/// Where the text is or would go. `change` is `None` for a query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Inserted {
    pub(crate) range: TextRange,
    pub(crate) change: Option<TextChange>,
}

/// `InsertTextAtSelection`. The flag says whether a frame is wanted.
pub(crate) fn insert_at_selection(
    core: &mut HostCore,
    store: &mut TextStore,
    flags: u32,
    text: &[u16],
) -> Result<(Inserted, bool), StoreError> {
    let field = served_field(core, store);
    let selection = selected_range(field.as_ref());
    let state = field_state(field.as_ref());
    let held = store.locks.held();
    match store
        .composition
        .insert_at_selection(held, state, flags, selection, text)?
    {
        Insertion::Query(range) => Ok((
            Inserted {
                range,
                change: None,
            },
            false,
        )),
        Insertion::Edit(edit) => {
            let (change, wanted) = carry(core, store, edit);
            let inserted = Inserted {
                range: change.inserted(),
                change: Some(change),
            };
            Ok((inserted, wanted))
        }
    }
}

/// Carries out an edit, marks the composing range again, and records the change as the text
/// service's own. If the focus left the field, the change says that nothing went in.
fn carry(core: &mut HostCore, store: &mut TextStore, edit: TextEdit) -> (TextChange, bool) {
    let TextEdit { edits, open } = edit;
    let id = core.focused_element();
    let mut wanted = apply(core, id, edits);
    let field = served_field(core, store).filter(|_| core.focused_element() == id);
    let len = field.as_ref().map_or(0, |field| field.len);
    if field.is_none() {
        // Nothing is marked in a field that became a secret.
        store.composition.forget();
    }
    let finished = store.composition.finish(open, len);
    let caret = field.map(|field| field.selection.end);
    store.composition.wrote(finished.change, caret);
    wanted |= apply(core, id, finished.edits);
    if core.focused_element() == id {
        follow(core, store);
    }
    store.locks.service_changed(finished.change);
    (finished.change, wanted)
}

/// Applies the edits while the field `id` has the focus, and drops the rest once an edit has moved
/// it. True when a frame is wanted.
fn apply(core: &mut HostCore, id: Option<ElementId>, edits: Edits) -> bool {
    edits
        .into_iter()
        .flatten()
        .fold(false, |wanted, edit| core.ime_edit_in(id, edit) | wanted)
}

/// Takes over the field's composing range.
fn follow(core: &HostCore, store: &mut TextStore) {
    let composing = core
        .app()
        .ime_selection()
        .and_then(|(selection, _)| selection.composing);
    store.composition.follow(composing);
}

/// `QueryInsert`, which needs no lock.
pub(crate) fn query_insert(
    core: &HostCore,
    store: &TextStore,
    ends: (i32, i32),
) -> Result<TextRange, StoreError> {
    TextRange::checked(ends.0, ends.1, field_len(core, store)).map_err(|_| StoreError::BadArgument)
}

/// `GetTextExt`: the box in client px (x, y, width, height). A caret has one too.
pub(crate) fn text_box(
    core: &HostCore,
    store: &TextStore,
    ends: (i32, i32),
) -> Result<[f32; 4], StoreError> {
    check_read(store)?;
    let field = served_field(core, store).ok_or(StoreError::NoLayout)?;
    let range = TextRange::checked(ends.0, ends.1, field.len)?;
    let (start, end) = if field.config.copy_allowed {
        (range.start, range.end)
    } else {
        (0, field.len)
    };
    core.app().ime_rect(start, end).ok_or(StoreError::NoLayout)
}

/// `GetACPFromPoint`, for a point in client px.
pub(crate) fn offset_at(
    core: &HostCore,
    store: &TextStore,
    (x_px, y_px): (f32, f32),
) -> Result<usize, StoreError> {
    check_read(store)?;
    let field = served_field(core, store).ok_or(StoreError::NoLayout)?;
    let nearest = core.app().ime_offset_at(x_px, y_px);
    let offset = nearest.ok_or(StoreError::NoLayout)?;
    if field.config.copy_allowed {
        Ok(offset)
    } else {
        Ok(field.selection.end)
    }
}

/// Converts a box in client px to a `RECT` on the screen (left, top, right, bottom).
pub(crate) fn screen_rect([x, y, width, height]: [f32; 4], origin: ScreenPoint) -> [i32; 4] {
    // `as` saturates, and turns a NaN into 0.
    let at = |offset: i32, px: f32| offset.saturating_add(px.round() as i32);
    [
        at(origin.x_px, x),
        at(origin.y_px, y),
        at(origin.x_px, x + width),
        at(origin.y_px, y + height),
    ]
}

/// Converts a point on the screen to client px.
pub(crate) fn client_point(point: ScreenPoint, origin: ScreenPoint) -> (f32, f32) {
    let px = |at: i32, corner: i32| f64::from(at) - f64::from(corner);
    (
        px(point.x_px, origin.x_px) as f32,
        px(point.y_px, origin.y_px) as f32,
    )
}

/// `OnStartComposition`. `extent` is `None` when the range could not be read. Returns whether the
/// composition is allowed, and whether a frame is wanted.
pub(crate) fn composition_started(
    core: &mut HostCore,
    store: &mut TextStore,
    extent: Option<(i32, i32)>,
) -> (bool, bool) {
    let Some(field) = served_field(core, store) else {
        return (false, false);
    };
    let range =
        extent.and_then(|(start, count)| TextRange::from_extent(start, count, field.len).ok());
    let Some(edits) =
        range.and_then(|range| store.composition.start(range, field.config.read_only))
    else {
        return (false, false);
    };
    let id = core.focused_element();
    let wanted = apply(core, id, edits);
    follow(core, store);
    (true, wanted)
}

/// `OnUpdateComposition`. `extent` is `None` when the range did not change. True when a frame is
/// wanted.
pub(crate) fn composition_updated(
    core: &mut HostCore,
    store: &mut TextStore,
    extent: Option<(i32, i32)>,
) -> bool {
    let Some(field) = served_field(core, store) else {
        return false;
    };
    let range = match extent {
        None => None,
        Some((start, count)) => match TextRange::from_extent(start, count, field.len) {
            Ok(range) => Some(range),
            Err(_) => return false,
        },
    };
    let id = core.focused_element();
    let wanted = apply(core, id, store.composition.update(range));
    follow(core, store);
    wanted
}

/// `OnEndComposition`. The composed text stays. True when a frame is wanted.
pub(crate) fn composition_ended(core: &mut HostCore, store: &mut TextStore) -> bool {
    let id = core.focused_element();
    apply(core, id, store.composition.end())
}

/// What `RequestLock` needs. The sink can call the store back, so no borrow of the bookkeeping is
/// held across its calls.
pub(crate) trait LockSteps {
    /// Runs `step` on the bookkeeping with the served field's length. `None` when it cannot be
    /// reached: the client runs, or the app is gone.
    fn book<R>(&self, step: impl FnOnce(&mut TextStore, usize) -> R) -> Option<R>;
    /// Calls the sink's `OnLockGranted` and returns its result.
    fn granted(&self, lock: Lock) -> i32;
    fn notify(&self, notices: Notices);
}

/// `RequestLock`: the method's result, and the one for `phrSession`. After the lock, one that
/// waited is granted, and then the sink hears of the app's own changes.
pub(crate) fn request_lock(steps: &impl LockSteps, flags: u32) -> (i32, i32) {
    let Some(answer) = steps.book(|store, _| store.locks.request(flags)) else {
        return LockAnswer::Refused.result_codes();
    };
    let LockAnswer::Granted(lock) = answer else {
        return answer.result_codes();
    };
    let session = steps.granted(lock);
    while let Some(Some(next)) = steps.book(|store, _| store.locks.release()) {
        steps.granted(next);
    }
    if let Some(Some(notices)) = steps.book(|store, len| store.lock_notices(len)) {
        steps.notify(notices);
    }
    (S_OK, session)
}
