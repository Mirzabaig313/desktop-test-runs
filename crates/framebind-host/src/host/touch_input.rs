//! A pointer of a `MotionEvent`, and the filter that drops touches while another app's window
//! covers this one ([`AppConfig::accept_obscured_touches`] turns it off).
//!
//! `View.setFilterTouchesWhenObscured` would not be enough: it drops only the view's own dispatch,
//! and `Activity.onTouchEvent` still gets the event.
//!
//! [`AppConfig::accept_obscured_touches`]: crate::AppConfig::accept_obscured_touches

use framebind_core::{PointerEvent, PointerPhase};

use super::{ACTION_CANCEL, ACTION_DOWN, ACTION_MOVE, ACTION_POINTER_DOWN};
use super::{ACTION_POINTER_UP, ACTION_UP, HostCore, pointer_id};

/// `MotionEvent.FLAG_WINDOW_IS_OBSCURED`: another app's window covers this one at the event's
/// position.
pub const FLAG_WINDOW_IS_OBSCURED: i32 = 0x1;
/// `MotionEvent.FLAG_WINDOW_IS_PARTIALLY_OBSCURED` (API 29): another window covers part of this
/// one, but not at the event's position.
pub const FLAG_WINDOW_IS_PARTIALLY_OBSCURED: i32 = 0x2;

/// One pointer of a touch event, unchecked. [`HostCore::touch`](super::HostCore::touch) checks
/// every field.
#[derive(Clone, Copy, Debug)]
pub struct PointerSample {
    /// `getActionMasked`.
    pub action: i32,
    /// `getPointerId`.
    pub pointer: i32,
    /// `getToolType`.
    pub tool_type: i32,
    /// In view px.
    pub x: f32,
    /// In view px.
    pub y: f32,
    /// In ns.
    pub time_ns: i64,
    /// `getFlags`.
    pub flags: i32,
}

impl PointerSample {
    /// A pointer of an event without flags.
    pub const fn new(
        action: i32,
        pointer: i32,
        tool_type: i32,
        x: f32,
        y: f32,
        time_ns: i64,
    ) -> PointerSample {
        PointerSample {
            action,
            pointer,
            tool_type,
            x,
            y,
            time_ns,
            flags: 0,
        }
    }

    /// The same pointer, of an event with `flags`.
    #[must_use]
    pub const fn with_flags(mut self, flags: i32) -> PointerSample {
        self.flags = flags;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Obscuring {
    /// Neither flag is set.
    Clear,
    /// Another window covers part of this one, elsewhere.
    Partly,
    /// Another window covers this one where the event landed.
    Fully,
}

impl Obscuring {
    pub(super) fn of(flags: i32) -> Obscuring {
        if flags & FLAG_WINDOW_IS_OBSCURED != 0 {
            Obscuring::Fully
        } else if flags & FLAG_WINDOW_IS_PARTIALLY_OBSCURED != 0 {
            Obscuring::Partly
        } else {
            Obscuring::Clear
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    Pass,
    /// The app never sees the event.
    Drop,
    /// The window got covered during the gesture. The app gets a `Cancel` for every pointer instead
    /// of the event, and this pointer's later events are dropped.
    Cancel,
}

/// The pointers whose events are dropped until their `Up`, one bit per pointer id.
#[derive(Debug)]
pub(super) struct ObscuredFilter {
    accept: bool,
    dropped: u32,
}

impl ObscuredFilter {
    pub(super) fn new(accept: bool) -> ObscuredFilter {
        ObscuredFilter { accept, dropped: 0 }
    }

    /// Judges one event of `pointer`, an id of at most 31.
    ///
    /// A fully obscured `Down` starts no gesture. A `Move` or `Up` that is fully obscured cancels a
    /// running one, so an obscured `Up` never taps. A partly obscured event passes. `Cancel` always
    /// passes and resets the filter.
    pub(super) fn judge(&mut self, action: i32, pointer: u32, flags: i32) -> Verdict {
        if self.accept {
            return Verdict::Pass;
        }
        let bit = 1_u32 << pointer;
        let covered = Obscuring::of(flags) == Obscuring::Fully;
        match action {
            ACTION_CANCEL => {
                self.dropped = 0;
                Verdict::Pass
            }
            ACTION_DOWN | ACTION_POINTER_DOWN => {
                if action == ACTION_DOWN {
                    self.dropped = 0;
                }
                self.dropped &= !bit;
                if covered {
                    self.dropped |= bit;
                    Verdict::Drop
                } else {
                    Verdict::Pass
                }
            }
            ACTION_UP | ACTION_POINTER_UP => {
                let was_dropped = self.dropped & bit != 0;
                self.dropped &= !bit;
                match (was_dropped, covered) {
                    (true, _) => Verdict::Drop,
                    (false, true) => Verdict::Cancel,
                    (false, false) => Verdict::Pass,
                }
            }
            ACTION_MOVE if self.dropped & bit != 0 => Verdict::Drop,
            ACTION_MOVE if covered => {
                self.dropped |= bit;
                Verdict::Cancel
            }
            _ => Verdict::Pass,
        }
    }
}

impl HostCore {
    /// Cancels one pointer and leaves the others' gestures alone, unlike `ACTION_CANCEL`. Returns
    /// true if a frame is wanted. An invalid id is ignored. A held accent stays.
    pub fn cancel_pointer(&mut self, pointer: i32, time_ns: i64) -> bool {
        let Some(id) = pointer_id(pointer) else {
            return false;
        };
        let time_ns = self.take_event_time(time_ns);
        self.release_ns = 0;
        // For the filter this ends the pointer, like an `Up`.
        if self.obscured.judge(ACTION_POINTER_UP, id, 0) == Verdict::Drop {
            return false;
        }
        let cancel = PointerEvent::touch(PointerPhase::Cancel, id, 0.0, 0.0, time_ns);
        let wanted = self.pointer(cancel);
        self.frame_due |= wanted;
        wanted
    }

    /// Applies the obscured-touch filter. `None` lets the event through. `Some` refuses it and says
    /// whether a frame is wanted.
    ///
    /// A dropped `Down` still ends a gesture whose `Up` was lost, as any `Down` does. It leaves a
    /// held accent alone.
    pub(super) fn refuse_obscured(
        &mut self,
        action: i32,
        id: u32,
        flags: i32,
        time_ns: i64,
    ) -> Option<bool> {
        let wanted = match self.obscured.judge(action, id, flags) {
            Verdict::Pass => return None,
            Verdict::Drop if action == ACTION_DOWN => self.pointer(PointerEvent::cancel(time_ns)),
            Verdict::Drop => false,
            Verdict::Cancel => self.pointer(PointerEvent::cancel(time_ns)),
        };
        self.release_ns = 0;
        self.frame_due |= wanted;
        Some(wanted)
    }
}
