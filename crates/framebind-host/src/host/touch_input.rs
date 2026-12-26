//! One pointer of a `MotionEvent` as Kotlin sends it, and the filter that drops the touches
//! another app's window covers ([`AppConfig::accept_obscured_touches`] turns it off).
//!
//! The flags are the event's own (`MotionEvent.getFlags()`), hostile input like every value
//! from the shell: only the two bits below are read, and every other bit is ignored. The
//! decision is made here and not in Kotlin because `View.setFilterTouchesWhenObscured` drops
//! only the view's own dispatch, and `Activity.onTouchEvent` receives the event anyway.
//!
//! [`AppConfig::accept_obscured_touches`]: crate::AppConfig::accept_obscured_touches

use framebind_core::{PointerEvent, PointerPhase};

use super::{ACTION_CANCEL, ACTION_DOWN, ACTION_MOVE, ACTION_POINTER_DOWN};
use super::{ACTION_POINTER_UP, ACTION_UP, HostCore, MAX_POINTER_ID, touch_time};

/// `MotionEvent.FLAG_WINDOW_IS_OBSCURED` (`0x1`, API 9): the window the event went to is
/// covered, at the event's position, by another visible window that is not the app's own.
pub const FLAG_WINDOW_IS_OBSCURED: i32 = 0x1;
/// `MotionEvent.FLAG_WINDOW_IS_PARTIALLY_OBSCURED` (`0x2`, API 29): another window covers some
/// of the app's window, but not at the event's position. The NDK's `input.h` names only the
/// first flag, so this value is the Java API's.
pub const FLAG_WINDOW_IS_PARTIALLY_OBSCURED: i32 = 0x2;

/// One pointer of a platform touch event (Android's `MotionEvent`), as the platform side hands
/// it over. [`HostCore::touch`] checks every field.
///
/// [`HostCore::touch`]: super::HostCore::touch
#[derive(Clone, Copy, Debug)]
pub struct PointerSample {
    /// `getActionMasked`.
    pub action: i32,
    /// The pointer's `getPointerId`.
    pub pointer: i32,
    /// The pointer's `getToolType`.
    pub tool_type: i32,
    /// Position in view px.
    pub x: f32,
    /// Position in view px.
    pub y: f32,
    /// The event time in ns.
    pub time_ns: i64,
    /// The event's `getFlags`; zero for a touch with no flag set.
    pub flags: i32,
}

impl PointerSample {
    /// A pointer of an event with no flag set.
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

    /// The same pointer of an event with the flags `flags`.
    #[must_use]
    pub const fn with_flags(mut self, flags: i32) -> PointerSample {
        self.flags = flags;
        self
    }
}

/// How much of the app's window another app's window covers where an event landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Obscuring {
    /// Neither flag is set (or only bits the host does not know).
    Clear,
    /// Another window covers part of the window, elsewhere on screen.
    Partly,
    /// Another window covers the window where the event landed.
    Fully,
}

impl Obscuring {
    /// Reads the two known bits of `flags`; any other bit is ignored.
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

/// What the host does with one pointer of an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// The event goes on to the app.
    Pass,
    /// The event is dropped: the app never sees it.
    Drop,
    /// The pointer's gesture was clean and the window is covered now: the app gets a `Cancel`
    /// in place of the event, and the pointer's later events are dropped. The `Cancel` ends
    /// every pointer's gesture, not only this pointer's (`PointerEvent::cancel`).
    Cancel,
}

/// The pointers whose events are dropped until their `Up`, one bit per pointer id (the ids the
/// host accepts are 0 to 31), and whether the app opted out of dropping.
#[derive(Debug)]
pub(super) struct ObscuredFilter {
    accept: bool,
    dropped: u32,
}

impl ObscuredFilter {
    /// A filter that drops obscured touches, or passes every touch when `accept` is true.
    pub(super) fn new(accept: bool) -> ObscuredFilter {
        ObscuredFilter { accept, dropped: 0 }
    }

    /// Judges one pointer's event. `pointer` is an id the host accepted (at most 31).
    ///
    /// A `Down` decides its pointer afresh: a fully obscured one starts no gesture and its
    /// pointer's events are dropped until its `Up`. A `Move` or an `Up` that arrives fully
    /// obscured for a pointer that is not dropped cancels the gesture, so an obscured `Up`
    /// never taps. A partly obscured event passes. `Cancel` always passes and forgets every
    /// dropped pointer.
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
                // The first finger of a new gesture forgets every earlier one.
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
    /// Takes one pointer away and leaves the others' gestures as they are: for a platform that
    /// cancels a single pointer, where `ACTION_CANCEL` ([`HostCore::touch`]) ends every
    /// pointer's. `pointer` is the id its touches carry. Returns true when a frame is wanted.
    ///
    /// The id and the time are checked as a touch's are, and an id out of range changes nothing.
    /// A pointer whose touches are dropped (obscured) ends its drop, and the app hears nothing.
    /// A held accent stays: one pointer's end moves neither the caret nor the focus.
    pub fn cancel_pointer(&mut self, pointer: i32, time_ns: i64) -> bool {
        let Some(id) = u32::try_from(pointer)
            .ok()
            .filter(|&id| id <= MAX_POINTER_ID)
        else {
            return false;
        };
        let time_ns = touch_time(self.last_touch_ns, time_ns);
        self.last_touch_ns = time_ns;
        self.release_ns = 0;
        // To the filter this is the pointer's end, as its `Up` is.
        if self.obscured.judge(ACTION_POINTER_UP, id, 0) == Verdict::Drop {
            return false;
        }
        let cancel = PointerEvent::touch(PointerPhase::Cancel, id, 0.0, 0.0, time_ns);
        let wanted = self.pointer(cancel);
        self.frame_due |= wanted;
        wanted
    }

    /// Applies the obscured-touch filter to one pointer. `Some(wanted)` means the event is
    /// refused and `wanted` is the answer to Kotlin; `None` lets it go on. A refused event is
    /// not an `Up` the app handled, so no fling counts from it.
    ///
    /// A dropped `Down` still ends a gesture an earlier `Down` left open (its `Up` or `Cancel`
    /// was lost), as a clean `Down` does, with a `Cancel` that carries no position. It leaves
    /// a held accent alone: a dropped touch moves neither the caret nor the focus.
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
