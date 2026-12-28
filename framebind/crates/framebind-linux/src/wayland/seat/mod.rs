//! Which seat and which of its devices the host uses, and which window has their focus.
//!
//! The host uses one seat, the first in the compositor's list. When it goes away the next one is
//! used.

use std::ops::RangeInclusive;

use crate::wayland::keyboard::KeyboardSignal;
use crate::wayland::window::WindowId;

/// Version 5 has `wl_pointer.frame` and the axis events a touchpad needs. 9 is the last version
/// whose events are handled here.
pub(crate) const SEAT_VERSIONS: RangeInclusive<u32> = 5..=9;

/// Bits of `wl_seat.capability`.
const CAPABILITY_POINTER: u32 = 1;
const CAPABILITY_KEYBOARD: u32 = 2;
const CAPABILITY_TOUCH: u32 = 4;

/// The devices the host uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Devices {
    pub(crate) pointer: bool,
    pub(crate) keyboard: bool,
    pub(crate) touch: bool,
}

impl Devices {
    /// Unknown bits are ignored.
    pub(crate) fn of(capabilities: u32) -> Devices {
        Devices {
            pointer: capabilities & CAPABILITY_POINTER != 0,
            keyboard: capabilities & CAPABILITY_KEYBOARD != 0,
            touch: capabilities & CAPABILITY_TOUCH != 0,
        }
    }
}

/// An entry of the compositor's registry.
#[derive(Clone, Copy)]
pub(crate) struct ListedGlobal<'a> {
    pub(crate) name: u32,
    pub(crate) interface: &'a str,
    pub(crate) version: u32,
}

/// The name of the first usable seat and the version to bind.
pub(crate) fn choose_seat<'a>(
    globals: impl Iterator<Item = ListedGlobal<'a>>,
) -> Option<(u32, u32)> {
    let mut seats = globals
        .filter(|global| global.interface == "wl_seat" && global.version >= *SEAT_VERSIONS.start());
    seats
        .next()
        .map(|seat| (seat.name, seat.version.min(*SEAT_VERSIONS.end())))
}

/// The window a device's events are for. Only its enter and leave name a surface.
#[derive(Default)]
pub(crate) struct WindowFocus {
    over: Option<WindowId>,
}

impl WindowFocus {
    pub(crate) fn window(&self) -> Option<WindowId> {
        self.over
    }

    /// `window` is `None` for a surface the host did not create. Returns the previous window if its
    /// leave never came.
    pub(crate) fn enter(&mut self, window: Option<WindowId>) -> Option<WindowId> {
        let before = std::mem::replace(&mut self.over, window);
        before.filter(|_| before != window)
    }

    /// Returns the window the device left.
    pub(crate) fn leave(&mut self) -> Option<WindowId> {
        self.over.take()
    }
}

/// The window a keyboard event is for. Modifiers and the repeat pace may come before any enter, so
/// they go to `only`, the process's window.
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
