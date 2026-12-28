//! The platform requests as `nativeTakeRequest` hands them to Kotlin. `HostActivity` mirrors the
//! kinds and slots by name, and both sides' tests read
//! `android/host/src/test/resources/request-and-back-codes.txt`.

use std::fmt;

use framebind_core::{AutofillId, FlingAxis, Haptic, ImeSelection, PlatformRequest};
use zeroize::Zeroize;

/// The kind and a request's four numbers.
pub const REQUEST_ARRAY_LENGTH: usize = 5;

/// Request kinds, in slot 0.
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
/// Input restarts on the field that already has the focus. Kotlin does not show the keyboard.
pub const REQUEST_RESTART_INPUT: i32 = 9;
pub const REQUEST_OPEN_URL: i32 = 10;
pub const REQUEST_SHARE_TEXT: i32 = 11;
pub const REQUEST_HAPTIC: i32 = 12;
pub const REQUEST_OPEN_APP_SETTINGS: i32 = 13;
/// What Android's `AutofillManager` is told: a hinted field was entered, it was left or edited, the
/// form has gone.
pub const REQUEST_AUTOFILL_ENTER: i32 = 14;
pub const REQUEST_AUTOFILL_EXIT: i32 = 15;
pub const REQUEST_AUTOFILL_CANCEL: i32 = 16;

/// The axis of a fling start.
pub const FLING_AXIS_VERTICAL: i64 = 0;
pub const FLING_AXIS_HORIZONTAL: i64 = 1;

/// The kind of a haptic.
pub const HAPTIC_TAP: i64 = 0;
pub const HAPTIC_LONG_PRESS: i64 = 1;
pub const HAPTIC_SELECTION: i64 = 2;
pub const HAPTIC_TOGGLE_ON: i64 = 3;
pub const HAPTIC_TOGGLE_OFF: i64 = 4;
pub const HAPTIC_CONFIRM: i64 = 5;
pub const HAPTIC_REJECT: i64 = 6;
pub const HAPTIC_THRESHOLD: i64 = 7;

/// Slots by request kind. For `StartInput`, `RestartInput` and `SelectionChanged`, in UTF-16 units.
/// The composing range is -1 and -1 without one.
pub const SLOT_SELECTION_START: usize = 1;
pub const SLOT_SELECTION_END: usize = 2;
pub const SLOT_COMPOSING_START: usize = 3;
pub const SLOT_COMPOSING_END: usize = 4;
/// `Copy`. The sensitive slot is 1 when the text is sensitive.
pub const SLOT_COPY_SENSITIVE: usize = 1;
pub const SLOT_COPY_SERIAL: usize = 2;
/// `ClearClipboard`: the serial of the copy to clear.
pub const SLOT_CLEAR_CLIPBOARD_SERIAL: usize = 2;
/// `FlingStart`, whose last slot is the event time of the finger's `Up` in ns, or 0. `FlingStop`
/// has the id alone.
pub const SLOT_FLING_ID: usize = 1;
pub const SLOT_FLING_SPEED_PX: usize = 2;
pub const SLOT_FLING_AXIS: usize = 3;
pub const SLOT_FLING_UP_NS: usize = 4;
/// `Haptic`: a `HAPTIC_*` value.
pub const SLOT_HAPTIC_KIND: usize = 1;
/// `AutofillEnter` and `AutofillExit`.
pub const SLOT_AUTOFILL_ID: usize = 1;

/// One platform request as `nativeTakeRequest` hands it over. Unused numbers are 0. The text of a
/// copy, a link or a share is wiped on drop, and `Debug` shows only its length.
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
    /// The array `nativeTakeRequest` writes.
    pub fn numbers(&self) -> [i64; REQUEST_ARRAY_LENGTH] {
        let [a, b, c, d] = self.args;
        [i64::from(self.kind), a, b, c, d]
    }

    /// Sets the number in `slot`, one of the `SLOT_*`.
    ///
    /// # Panics
    ///
    /// If `slot` is 0 or past the array.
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

/// `r` as Kotlin reads it. The up time of a `FlingStart` stays 0 here; `Host::take_request` sets
/// it.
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
            request(kind, &selection(s))
        }
        PlatformRequest::SelectionChanged(s) => request(REQUEST_SELECTION_CHANGED, &selection(s)),
        PlatformRequest::HideKeyboard => request(REQUEST_HIDE_KEYBOARD, &[]),
        PlatformRequest::ShowKeyboard => request(REQUEST_SHOW_KEYBOARD, &[]),
        PlatformRequest::Paste => request(REQUEST_PASTE, &[]),
        PlatformRequest::Copy {
            text,
            sensitive,
            serial,
        } => {
            let slots = [
                (SLOT_COPY_SENSITIVE, i64::from(sensitive)),
                (SLOT_COPY_SERIAL, serial_number(serial)),
            ];
            with_text(request(REQUEST_COPY, &slots), text)
        }
        PlatformRequest::ClearClipboard { serial } => request(
            REQUEST_CLEAR_CLIPBOARD,
            &[(SLOT_CLEAR_CLIPBOARD_SERIAL, serial_number(serial))],
        ),
        PlatformRequest::FlingStart { id, speed, axis } => {
            let axis = match axis {
                FlingAxis::Vertical => FLING_AXIS_VERTICAL,
                FlingAxis::Horizontal => FLING_AXIS_HORIZONTAL,
            };
            request(
                REQUEST_FLING_START,
                &[
                    (SLOT_FLING_ID, i64::from(id.get())),
                    (SLOT_FLING_SPEED_PX, speed_px(speed, density)),
                    (SLOT_FLING_AXIS, axis),
                ],
            )
        }
        PlatformRequest::FlingStop { id } => {
            request(REQUEST_FLING_STOP, &[(SLOT_FLING_ID, i64::from(id.get()))])
        }
        PlatformRequest::OpenUrl { url } => with_text(request(REQUEST_OPEN_URL, &[]), url),
        PlatformRequest::ShareText { text } => with_text(request(REQUEST_SHARE_TEXT, &[]), text),
        PlatformRequest::Haptic(kind) => {
            request(REQUEST_HAPTIC, &[(SLOT_HAPTIC_KIND, haptic_number(kind))])
        }
        PlatformRequest::OpenAppSettings => request(REQUEST_OPEN_APP_SETTINGS, &[]),
    }
}

pub fn autofill_request(kind: i32, id: Option<AutofillId>) -> Request {
    match id {
        Some(id) => request(kind, &[(SLOT_AUTOFILL_ID, i64::from(id.get()))]),
        None => request(kind, &[]),
    }
}

/// A request without text. `slots` names each number by its `SLOT_*`; the others are 0.
fn request(kind: i32, slots: &[(usize, i64)]) -> Request {
    let mut request = Request {
        kind,
        args: [0; 4],
        text: None,
    };
    for &(slot, value) in slots {
        request.set_number(slot, value);
    }
    request
}

fn with_text(mut request: Request, text: String) -> Request {
    request.text = Some(text);
    request
}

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

/// Whole px/s for `OverScroller.fling`, which takes an `int`. At least 1, also for a NaN.
fn speed_px(speed_dp: f32, density: f32) -> i64 {
    // `as` saturates, and NaN becomes 0.
    ((speed_dp * density).round() as i64).clamp(1, i64::from(i32::MAX))
}

/// Saturates, so a serial never turns negative.
fn serial_number(serial: u64) -> i64 {
    i64::try_from(serial).unwrap_or(i64::MAX)
}
