//! The seat the host takes its input from (`wl_seat`): which one of the compositor's, and which
//! of its devices the host holds.
//!
//! Also which window the seat's pointer is over and which has its keyboard ([`WindowFocus`]),
//! and which window an event of the keyboard is for ([`keyboard_window`]).
//!
//! The host follows one seat, the first the compositor lists. When that seat goes away the next
//! one is taken, and a seat that comes while the host has none is taken too.

use std::ops::RangeInclusive;

use crate::wayland::keyboard::KeyboardSignal;
use crate::wayland::window::WindowId;

/// The versions of `wl_seat` the host can use. `wl_pointer.frame` and the axis events a touchpad
/// needs came with version 5; 8 has `axis_value120`, and 9 is the last one whose pointer, keyboard
/// and touch events this host reads.
pub(crate) const SEAT_VERSIONS: RangeInclusive<u32> = 5..=9;

/// `wl_seat.capability`.
const CAPABILITY_POINTER: u32 = 1;
const CAPABILITY_KEYBOARD: u32 = 2;
const CAPABILITY_TOUCH: u32 = 4;

/// The devices of a seat the host uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Devices {
    pub(crate) pointer: bool,
    pub(crate) keyboard: bool,
    pub(crate) touch: bool,
}

impl Devices {
    /// The devices in a `wl_seat.capabilities`. Bits the host does not know count for nothing.
    pub(crate) fn of(capabilities: u32) -> Devices {
        Devices {
            pointer: capabilities & CAPABILITY_POINTER != 0,
            keyboard: capabilities & CAPABILITY_KEYBOARD != 0,
            touch: capabilities & CAPABILITY_TOUCH != 0,
        }
    }
}

/// One of the compositor's globals, as the registry lists it.
#[derive(Clone, Copy)]
pub(crate) struct ListedGlobal<'a> {
    pub(crate) name: u32,
    pub(crate) interface: &'a str,
    pub(crate) version: u32,
}

/// The seat to take: the name of the first one listed and the version to bind it at, or `None`
/// when there is none the host can use.
pub(crate) fn choose_seat<'a>(
    globals: impl Iterator<Item = ListedGlobal<'a>>,
) -> Option<(u32, u32)> {
    let mut seats = globals
        .filter(|global| global.interface == "wl_seat" && global.version >= *SEAT_VERSIONS.start());
    seats
        .next()
        .map(|seat| (seat.name, seat.version.min(*SEAT_VERSIONS.end())))
}

/// The window a device's events are for, from its enter to its leave: the one the pointer is
/// over, or the one that has the keyboard. Only those two events name a surface; the others are
/// for this window.
#[derive(Default)]
pub(crate) struct WindowFocus {
    over: Option<WindowId>,
}

impl WindowFocus {
    /// The window the device's events are for now.
    pub(crate) fn window(&self) -> Option<WindowId> {
        self.over
    }

    /// The device entered `window`, or a surface the host did not make (`None`). Returns the
    /// window to tell of a leave: the one it was in, when its own leave never came.
    pub(crate) fn enter(&mut self, window: Option<WindowId>) -> Option<WindowId> {
        let before = std::mem::replace(&mut self.over, window);
        before.filter(|_| before != window)
    }

    /// The device left. Returns the window to tell.
    pub(crate) fn leave(&mut self) -> Option<WindowId> {
        self.over.take()
    }
}

/// The window an event of the keyboard is for: a key, an enter and a leave go to `focused`, the
/// window that has the keyboard, and to none without one; the modifiers and the repeat's pace,
/// which name no surface and may come before any enter, go to `only`, the process's window.
pub(crate) fn keyboard_window(
    signal: &KeyboardSignal,
    focused: Option<WindowId>,
    only: WindowId,
) -> Option<WindowId> {
    match signal {
        KeyboardSignal::Modifiers(_) | KeyboardSignal::RepeatInfo { .. } => Some(only),
        KeyboardSignal::Enter | KeyboardSignal::Leave | KeyboardSignal::Key { .. } => focused,
    }
}

#[cfg(test)]
mod tests;
