//! The seat the host takes its input from (`wl_seat`): which one of the compositor's, and which
//! of its devices the host holds.
//!
//! The host follows one seat, the first the compositor lists. When that seat goes away the next
//! one is taken, and a seat that comes while the host has none is taken too.

use std::ops::RangeInclusive;

/// The versions of `wl_seat` the host can use. `wl_pointer.frame` and the axis events a touchpad
/// needs came with version 5; 8 has `axis_value120`, and 9 is the last one whose pointer and touch
/// events this host reads.
pub(crate) const SEAT_VERSIONS: RangeInclusive<u32> = 5..=9;

/// `wl_seat.capability`.
const CAPABILITY_POINTER: u32 = 1;
const CAPABILITY_TOUCH: u32 = 4;

/// The devices of a seat the host uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Devices {
    pub(crate) pointer: bool,
    pub(crate) touch: bool,
}

impl Devices {
    /// The devices in a `wl_seat.capabilities`. Bits the host does not know count for nothing.
    pub(crate) fn of(capabilities: u32) -> Devices {
        Devices {
            pointer: capabilities & CAPABILITY_POINTER != 0,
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

#[cfg(test)]
mod tests;
