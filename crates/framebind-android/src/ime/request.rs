//! The platform requests as `nativeTakeRequest` hands them to Kotlin: their kinds and the
//! slots of their numbers, which `HostActivity` mirrors by name, and their encoding. Both
//! sides' tests read one shared list of these codes,
//! `android/host/src/test/resources/request-and-back-codes.txt`.

use std::fmt;

use framebind_core::{AutofillId, FlingAxis, Haptic, ImeSelection, PlatformRequest};
use zeroize::Zeroize;

/// The length of `nativeTakeRequest`'s array: the kind, then a request's four numbers. A
/// shorter array takes no request. `HostActivity.REQUEST_ARRAY_LENGTH` is its twin.
pub const REQUEST_ARRAY_LENGTH: usize = 5;

/// `nativeTakeRequest` kinds, the array's slot 0 (`HostActivity`'s `REQUEST_*` twins).
pub const REQUEST_NONE: i32 = -1;
pub const REQUEST_START_INPUT: i32 = 0;
pub const REQUEST_HIDE_KEYBOARD: i32 = 1;
pub const REQUEST_SELECTION_CHANGED: i32 = 2;
pub const REQUEST_COPY: i32 = 3;
pub const REQUEST_CLEAR_CLIPBOARD: i32 = 4;
pub const REQUEST_PASTE: i32 = 5;
pub const REQUEST_SHOW_KEYBOARD: i32 = 6;
pub const REQUEST_FLING_START: i32 = 7;
pub const REQUEST_FLING_STOP: i32 = 8;
/// A `StartInput` on the field that had the focus already (`focus_moved` false): Kotlin
/// restarts input and does not show the keyboard.
pub const REQUEST_RESTART_INPUT: i32 = 9;
/// The host actions: open a link (its text is the link), share a text (its text), play a
/// haptic (`SLOT_HAPTIC_KIND`), open the app's settings page (no number, no text).
pub const REQUEST_OPEN_URL: i32 = 10;
pub const REQUEST_SHARE_TEXT: i32 = 11;
pub const REQUEST_HAPTIC: i32 = 12;
pub const REQUEST_OPEN_APP_SETTINGS: i32 = 13;
/// What Android's `AutofillManager` is told (`host::autofill`): the user is in a hinted field, or
/// left it or edited it (`SLOT_AUTOFILL_ID`), and the form has gone (no number).
pub const REQUEST_AUTOFILL_ENTER: i32 = 14;
pub const REQUEST_AUTOFILL_EXIT: i32 = 15;
pub const REQUEST_AUTOFILL_CANCEL: i32 = 16;

/// A fling start's axis number (`REQUEST_FLING_START`'s third number).
pub const FLING_AXIS_VERTICAL: i64 = 0;
pub const FLING_AXIS_HORIZONTAL: i64 = 1;

/// A haptic's kind number (`REQUEST_HAPTIC`'s `SLOT_HAPTIC_KIND`), one per `Haptic` in its
/// order (`HostActivity`'s `HAPTIC_*` twins).
pub const HAPTIC_TAP: i64 = 0;
pub const HAPTIC_LONG_PRESS: i64 = 1;
pub const HAPTIC_SELECTION: i64 = 2;
pub const HAPTIC_TOGGLE_ON: i64 = 3;
pub const HAPTIC_TOGGLE_OFF: i64 = 4;
pub const HAPTIC_CONFIRM: i64 = 5;
pub const HAPTIC_REJECT: i64 = 6;
pub const HAPTIC_THRESHOLD: i64 = 7;

/// Slots of `nativeTakeRequest`'s array, by kind (`HostActivity`'s `SLOT_*` twins); slot 0
/// holds the kind. `StartInput`, `RestartInput` and `SelectionChanged`: the selection and the
/// composing range in UTF-16 units, the composing range -1 and -1 without one.
pub const SLOT_SELECTION_START: usize = 1;
pub const SLOT_SELECTION_END: usize = 2;
pub const SLOT_COMPOSING_START: usize = 3;
pub const SLOT_COMPOSING_END: usize = 4;
/// `Copy`: 1 when the text is sensitive, and the copy's serial.
pub const SLOT_COPY_SENSITIVE: usize = 1;
pub const SLOT_COPY_SERIAL: usize = 2;
/// `ClearClipboard`: the serial of the copy to clear.
pub const SLOT_CLEAR_CLIPBOARD_SERIAL: usize = 2;
/// `FlingStart`: the id, the speed in px/s, the axis (`FLING_AXIS_*`) and the time of the
/// finger `Up` in ns (0 for none); `FlingStop`: the id.
pub const SLOT_FLING_ID: usize = 1;
pub const SLOT_FLING_SPEED_PX: usize = 2;
pub const SLOT_FLING_AXIS: usize = 3;
pub const SLOT_FLING_UP_NS: usize = 4;
/// `Haptic`: the kind's number (`HAPTIC_*`).
pub const SLOT_HAPTIC_KIND: usize = 1;
/// `AutofillEnter` and `AutofillExit`: the field's autofill id.
pub const SLOT_AUTOFILL_ID: usize = 1;

/// One platform request as `nativeTakeRequest` hands it over: `kind` (a `REQUEST_*`), four
/// numbers and, for a copy, a link or a share, its text. Unused numbers are 0.
///
/// The text is wiped when this drops, and its `Debug` shows only its length.
#[derive(PartialEq, Eq)]
pub struct Request {
    pub kind: i32,
    pub args: [i64; 4],
    pub text: Option<String>,
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("kind", &self.kind)
            .field("args", &self.args)
            .field("text_len", &self.text.as_ref().map(String::len))
            .finish()
    }
}

impl Request {
    /// The array `nativeTakeRequest` writes: the kind in slot 0, then the four numbers.
    pub fn numbers(&self) -> [i64; REQUEST_ARRAY_LENGTH] {
        let [a, b, c, d] = self.args;
        [i64::from(self.kind), a, b, c, d]
    }

    /// Sets the number in `slot` of [`numbers`](Self::numbers) (one of the `SLOT_*`).
    ///
    /// # Panics
    ///
    /// If `slot` is 0 (the kind) or past the array: a programming error.
    pub fn set_number(&mut self, slot: usize, value: i64) {
        self.args[slot - 1] = value;
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        if let Some(text) = &mut self.text {
            text.zeroize();
        }
    }
}

/// `r` as Kotlin reads it:
/// - `StartInput` (`REQUEST_START_INPUT` when the focus moved, else `REQUEST_RESTART_INPUT`)
///   and `SelectionChanged`: the selection's start and end, then the composing
///   range's, or -1 and -1 without one (UTF-16 units);
/// - `Copy`: 1 when sensitive, the serial, and the text;
/// - `ClearClipboard`: 0, the serial;
/// - `FlingStart`: the id, the speed in whole px/s at `density` (1 to `i32::MAX`), and the
///   axis (`FLING_AXIS_*`); the fourth number is 0 here, and `Host::take_request` sets it to
///   the checked time of the finger `Up` that started the fling; `FlingStop`: the id;
/// - `OpenUrl` and `ShareText`: no numbers, and the link or the text;
/// - `Haptic`: the kind's number (`HAPTIC_*`);
/// - the others: no numbers.
pub fn encode(r: PlatformRequest, density: f32) -> Request {
    let n = |v: usize| i64::try_from(v).unwrap_or(i64::MAX);
    let selection = |s: ImeSelection| {
        let (cs, ce) = s.composing.map_or((-1, -1), |(a, b)| (n(a), n(b)));
        [
            (SLOT_SELECTION_START, n(s.start)),
            (SLOT_SELECTION_END, n(s.end)),
            (SLOT_COMPOSING_START, cs),
            (SLOT_COMPOSING_END, ce),
        ]
    };
    // The numbers by slot name, the slots Kotlin reads them from; the others are 0.
    let numbers = |kind, slots: &[(usize, i64)]| {
        let mut request = Request {
            kind,
            args: [0; 4],
            text: None,
        };
        for &(slot, value) in slots {
            request.set_number(slot, value);
        }
        request
    };
    match r {
        PlatformRequest::StartInput {
            selection: s,
            focus_moved,
            ..
        } => {
            let kind = if focus_moved {
                REQUEST_START_INPUT
            } else {
                REQUEST_RESTART_INPUT
            };
            numbers(kind, &selection(s))
        }
        PlatformRequest::SelectionChanged(s) => numbers(REQUEST_SELECTION_CHANGED, &selection(s)),
        PlatformRequest::HideKeyboard => numbers(REQUEST_HIDE_KEYBOARD, &[]),
        PlatformRequest::ShowKeyboard => numbers(REQUEST_SHOW_KEYBOARD, &[]),
        PlatformRequest::Paste => numbers(REQUEST_PASTE, &[]),
        PlatformRequest::Copy {
            text,
            sensitive,
            serial,
        } => {
            let mut request = numbers(
                REQUEST_COPY,
                &[
                    (SLOT_COPY_SENSITIVE, i64::from(sensitive)),
                    (SLOT_COPY_SERIAL, serial_number(serial)),
                ],
            );
            request.text = Some(text);
            request
        }
        PlatformRequest::ClearClipboard { serial } => numbers(
            REQUEST_CLEAR_CLIPBOARD,
            &[(SLOT_CLEAR_CLIPBOARD_SERIAL, serial_number(serial))],
        ),
        PlatformRequest::FlingStart { id, speed, axis } => {
            let axis = match axis {
                FlingAxis::Vertical => FLING_AXIS_VERTICAL,
                FlingAxis::Horizontal => FLING_AXIS_HORIZONTAL,
            };
            numbers(
                REQUEST_FLING_START,
                &[
                    (SLOT_FLING_ID, i64::from(id.get())),
                    (SLOT_FLING_SPEED_PX, speed_px(speed, density)),
                    (SLOT_FLING_AXIS, axis),
                ],
            )
        }
        PlatformRequest::FlingStop { id } => {
            numbers(REQUEST_FLING_STOP, &[(SLOT_FLING_ID, i64::from(id.get()))])
        }
        PlatformRequest::OpenUrl { url } => with_text(numbers(REQUEST_OPEN_URL, &[]), url),
        PlatformRequest::ShareText { text } => with_text(numbers(REQUEST_SHARE_TEXT, &[]), text),
        PlatformRequest::Haptic(kind) => {
            numbers(REQUEST_HAPTIC, &[(SLOT_HAPTIC_KIND, haptic_number(kind))])
        }
        PlatformRequest::OpenAppSettings => numbers(REQUEST_OPEN_APP_SETTINGS, &[]),
    }
}

/// A request for Android's autofill (`REQUEST_AUTOFILL_*`), about the field `id` if it names one.
pub fn autofill_request(kind: i32, id: Option<AutofillId>) -> Request {
    let mut request = Request {
        kind,
        args: [0; 4],
        text: None,
    };
    if let Some(id) = id {
        request.set_number(SLOT_AUTOFILL_ID, i64::from(id.get()));
    }
    request
}

/// `request` with `text`, which it wipes when it drops.
fn with_text(mut request: Request, text: String) -> Request {
    request.text = Some(text);
    request
}

/// A haptic's kind number (`HAPTIC_*`).
fn haptic_number(kind: Haptic) -> i64 {
    match kind {
        Haptic::Tap => HAPTIC_TAP,
        Haptic::LongPress => HAPTIC_LONG_PRESS,
        Haptic::Selection => HAPTIC_SELECTION,
        Haptic::ToggleOn => HAPTIC_TOGGLE_ON,
        Haptic::ToggleOff => HAPTIC_TOGGLE_OFF,
        Haptic::Confirm => HAPTIC_CONFIRM,
        Haptic::Reject => HAPTIC_REJECT,
        Haptic::Threshold => HAPTIC_THRESHOLD,
    }
}

/// A fling's start speed in whole px/s, from 1 to `i32::MAX` (`OverScroller.fling` takes an
/// `int`, and a fling asked for is never 0). A NaN, which the core never sends, is 1.
fn speed_px(speed_dp: f32, density: f32) -> i64 {
    // `as` saturates, and NaN becomes 0.
    ((speed_dp * density).round() as i64).clamp(1, i64::from(i32::MAX))
}

/// A copy serial as a Java `long`. Serials count copies from 1, so `i64::MAX` is never
/// reached; saturating keeps it from turning negative if it were.
fn serial_number(serial: u64) -> i64 {
    i64::try_from(serial).unwrap_or(i64::MAX)
}
