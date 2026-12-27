//! The store's methods (`ITextStoreACP`, `ITfContextOwnerCompositionSink`) as functions of the
//! app's core and the store's bookkeeping, each with its arguments as plain numbers and its
//! answers as values the COM object writes out. The window's state runs each one with the
//! client free (`WindowState::text_store`).
//!
//! **The field served** is the focused field while the text services were pointed at a field
//! ([`TsfFocus::Field`](super::TsfFocus)) and its config is no secret. With none (no field, a
//! secret, or a new field whose context the window has not made yet) the store holds an empty,
//! read-only text with no place on the screen: a read finds nothing, an edit is refused.
//!
//! **The focus can move inside an edit.** Each step of an edit runs the app's own code, which can
//! give the focus to another field, a secret one too, while the text service holds its lock. The
//! steps left are for the field the edit began in, so they are dropped ([`apply`]), and the
//! answer is counted from the field served then, which is none: no length of the new field.
//!
//! **Checks.** A read needs a lock, an edit a read-write lock on a field that takes edits;
//! offsets, counts and flags are checked against the field before anything is read or decoded
//! (`crate::tsf_map`), and a refused call changes nothing. A text is decoded strictly, and only
//! once every other check passed.
//!
//! **What a text service reads.** `GetText` copies at most [`MAX_TEXT_READ_UNITS`] units a call,
//! and says where it stopped. Of a field that allows no copy (`InputConfig::copy_allowed`) it
//! reads what the text service wrote in the composition that runs
//! ([`CompositionMap::has_written`](crate::tsf_map::composition::CompositionMap::has_written)),
//! and a bullet for every other unit, so offsets still line up. The composing range alone does not
//! say it: a text service starts a composition over any text of the field and widens it as it
//! likes. The field's text stays where it is, as the Linux host sends no surrounding text of such
//! a field. This keeps the text from a text service that asks the store; one is a library in the
//! app's own process, which nothing here keeps from the app's memory. The text read is wiped once
//! copied out. A read counts units, so one that starts or ends inside a surrogate pair gives that
//! half, and every read with room gets on.
//!
//! **Where the text is.** The boxes of single characters, and the places a point falls on, tell
//! their widths, which hint at the text. So a field that allows no copy answers every range and
//! the caret with the box of its whole text, and every point with the end of its selection: the
//! candidate window opens at the text's start. What stays is the width of the whole text.

use std::fmt;

use framebind_core::image::Zeroizing;
use framebind_core::{ElementId, ImeSelection, ImeText, InputConfig};
use framebind_host::host::HostCore;

use super::store::TextStore;
use crate::messages::ScreenPoint;
use crate::tsf_map::composition::{Edits, Insertion, TextEdit, set_selection as selection_edit};
use crate::tsf_map::lock::{Lock, LockAnswer, Notices};
use crate::tsf_map::{FieldState, S_OK, StoreError, TextChange, TextRange};

/// The most UTF-16 units one `GetText` copies. The method may answer less than asked, with the
/// place to go on from, so a text service that reads the whole field reads it in parts, and no
/// call copies more than this.
pub(crate) const MAX_TEXT_READ_UNITS: usize = 4_096;

/// What a unit of a field that allows no copy reads as.
const BULLET: u16 = 0x2022;

/// `TS_STATUS`'s flags (`textstor.h`).
const TS_SD_READONLY: u32 = 0x1;
const TS_SD_TKBAUTOCORRECTENABLE: u32 = 0x8;
const TS_SD_TKBPREDICTIONENABLE: u32 = 0x10;
const TS_SS_NOHIDDENTEXT: u32 = 0x8;

/// `GetSelection`'s index of the selection a text service types at.
const TS_DEFAULT_SELECTION: u32 = u32::MAX;

/// `TsActiveSelEnd`: the end of a selection that moves.
pub(crate) const TS_AE_END: i32 = 2;

/// The focused field, when the store serves it (module docs).
struct ServedField {
    config: InputConfig,
    selection: ImeSelection,
    len: usize,
}

/// The field the store serves now, or `None` (module docs).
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

/// The served field as the edits see it: no field is an empty text that takes no edit.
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

/// The served field's length in UTF-16 units, 0 with none: what a lock's end owes notices for.
pub(crate) fn field_len(core: &HostCore, store: &TextStore) -> usize {
    served_field(core, store).map_or(0, |field| field.len)
}

/// Fails with [`StoreError::NoLock`] unless a text service holds a lock.
fn check_read(store: &TextStore) -> Result<(), StoreError> {
    match store.locks.held() {
        Some(_) => Ok(()),
        None => Err(StoreError::NoLock),
    }
}

/// `TS_STATUS`: a field that takes no edit, or none, is read-only; a field that asks for
/// suggestions takes the touch keyboard's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Status {
    pub(crate) dynamic: u32,
    pub(crate) fixed: u32,
}

/// `GetStatus`. It needs no lock.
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

/// A selection as `TS_SELECTION_ACP` holds it: its range and the end that moves.
///
/// Its `Debug` prints no offset.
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

/// `GetSelection` of `count` selections from `index`: the field has one, the default one, so
/// any other index fetches none. No field is a caret at 0. The app tells a selection's range,
/// not which end moves: it is the end.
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
    let (start, end) = served_field(core, store)
        .map_or((0, 0), |field| (field.selection.start, field.selection.end));
    Ok(Some(Selection {
        range: TextRange {
            start: start.min(end),
            end: start.max(end),
        },
        active_end: TS_AE_END,
    }))
}

/// `GetEndACP`: the field's length.
pub(crate) fn end(core: &HostCore, store: &TextStore) -> Result<usize, StoreError> {
    check_read(store)?;
    Ok(field_len(core, store))
}

/// What one `GetText` read: `copied` units into the caller's buffer, and the place of the
/// first unit it did not cover. A call with no buffer covers what it would have copied, for
/// the run it describes.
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

/// `GetText` of `ends` (`acpStart`, and `acpEnd` or -1 for the text's end) into `into`, the
/// caller's buffer (module docs).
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
    // The app rounds an offset inside a surrogate pair down to the pair. One unit more brings the
    // pair an end is in; a start in one brings the pair whole, and its first half is left out.
    let in_pair =
        part(range.start, range.start + 1).is_some_and(|text| text.encode_utf16().count() > 1);
    let text = part(range.start, range.start + want + 1);
    // A unit of a field that allows no copy is a bullet as it is written: its text never
    // reaches the caller's buffer, but for what the text service itself wrote as it composes.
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

/// Copies `units` into `into` as far as it reaches, each the unit itself where `shown` takes its
/// place in the field (counted from `start`) and a bullet elsewhere; how many.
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

/// `SetSelection` of `count` selections, the first over `ends` with `active_end`. True when a
/// frame is wanted.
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

/// `SetText` of `text` over `ends`: what the field took, and whether a frame is wanted.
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

/// What one `InsertTextAtSelection` did: where the text is or would go, and what the field
/// took (`None` for a query).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Inserted {
    pub(crate) range: TextRange,
    pub(crate) change: Option<TextChange>,
}

/// `InsertTextAtSelection` of `text` with `flags`, and whether a frame is wanted.
pub(crate) fn insert_at_selection(
    core: &mut HostCore,
    store: &mut TextStore,
    flags: u32,
    text: &[u16],
) -> Result<(Inserted, bool), StoreError> {
    let field = served_field(core, store);
    let selection = field
        .as_ref()
        .map_or(TextRange { start: 0, end: 0 }, |field| {
            let ImeSelection { start, end, .. } = field.selection;
            TextRange {
                start: start.min(end),
                end: start.max(end),
            }
        });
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

/// The second and third steps of an edit (`crate::tsf_map::composition`): its text in, the
/// composing range marked again, the map following the field, and the change noted as the
/// text service's own. Once the app's focus left the field, or the field became a secret, the
/// change says that nothing went in (module docs).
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

/// Hands each edit to the app in order, while the field `id` has the focus: the rest is dropped
/// once an edit moved it (module docs). True when a frame is wanted.
fn apply(core: &mut HostCore, id: Option<ElementId>, edits: Edits) -> bool {
    edits
        .into_iter()
        .flatten()
        .fold(false, |wanted, edit| core.ime_edit_in(id, edit) | wanted)
}

/// The composing range follows the field's own.
fn follow(core: &HostCore, store: &mut TextStore) {
    let composing = core
        .app()
        .ime_selection()
        .and_then(|(selection, _)| selection.composing);
    store.composition.follow(composing);
}

/// `QueryInsert` over `ends`: the text goes where it is asked. A range outside the text is
/// refused with `E_INVALIDARG`. It needs no lock.
pub(crate) fn query_insert(
    core: &HostCore,
    store: &TextStore,
    ends: (i32, i32),
) -> Result<TextRange, StoreError> {
    TextRange::checked(ends.0, ends.1, field_len(core, store)).map_err(|_| StoreError::BadArgument)
}

/// `GetTextExt` over `ends`: the text's box in client px (x, y, width, height). A caret, an
/// empty range, has one too. A field that allows no copy gives its whole text's (module docs).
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

/// `GetACPFromPoint` at `point_px`, in client px: the nearest place between two characters, or the
/// selection's end in a field that allows no copy (module docs).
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

/// `box_px` (x, y, width, height in client px) as a `RECT` on the screen (left, top, right,
/// bottom), for a client area whose corner is at `origin`.
pub(crate) fn screen_rect([x, y, width, height]: [f32; 4], origin: ScreenPoint) -> [i32; 4] {
    // `as` saturates a value past `i32` and makes a NaN 0.
    let at = |offset: i32, px: f32| offset.saturating_add(px.round() as i32);
    [
        at(origin.x_px, x),
        at(origin.y_px, y),
        at(origin.x_px, x + width),
        at(origin.y_px, y + height),
    ]
}

/// `point` on the screen as a place in the client area whose corner is at `origin`, in px.
pub(crate) fn client_point(point: ScreenPoint, origin: ScreenPoint) -> (f32, f32) {
    let px = |at: i32, corner: i32| f64::from(at) - f64::from(corner);
    (
        px(point.x_px, origin.x_px) as f32,
        px(point.y_px, origin.y_px) as f32,
    )
}

/// `OnStartComposition` over the composition's range, `extent` as `ITfRangeACP::GetExtent`
/// gave it (`None` when it could not be read): whether it is allowed (`pfOk`), and whether a
/// frame is wanted. Refused with no field served, over a range outside the text, in a read-only
/// field and while another runs.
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

/// `OnUpdateComposition` with the composition's new range, `None` when it did not change; one
/// outside the text changes nothing. Whether a frame is wanted.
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

/// `OnEndComposition`: the composed text stays. Whether a frame is wanted.
pub(crate) fn composition_ended(core: &mut HostCore, store: &mut TextStore) -> bool {
    let id = core.focused_element();
    apply(core, id, store.composition.end())
}

/// The steps of `RequestLock` on the store's bookkeeping, and the sink's calls. The sink can
/// call the store back, so the bookkeeping is not borrowed across them.
pub(crate) trait LockSteps {
    /// Runs `step` on the bookkeeping, with the served field's length; `None` when the
    /// bookkeeping cannot be reached (the client runs, or the app is gone).
    fn book<R>(&self, step: impl FnOnce(&mut TextStore, usize) -> R) -> Option<R>;
    /// The sink's `OnLockGranted` with `lock`, and what it returned.
    fn granted(&self, lock: Lock) -> i32;
    /// The sink's calls for `notices`.
    fn notify(&self, notices: Notices);
}

/// `RequestLock` with `flags`: the method's result and the one it writes to `phrSession`. A
/// lock granted now is granted on the sink, then the one that waited, and then the app's own
/// changes are told (`crate::tsf_map::lock`). Without the bookkeeping the request is refused.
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
