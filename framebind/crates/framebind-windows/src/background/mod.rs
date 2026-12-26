//! When the app is in the background on Windows (desktop spec §14.6): while its window is
//! minimised or the session is locked. A covered window and one that lost the focus are not.
//!
//! The shell carries a [`AppMove`] out with `HostCore::foreground`, which masks, wipes and purges;
//! on the return it also asks the clip policy (`ClipPolicy::returned`).

use crate::messages::window::{SizeChange, size};

#[cfg(test)]
mod tests;

/// The session changed: `wparam` says how. It comes to a window registered with
/// `WTSRegisterSessionNotification`.
pub(crate) const WM_WTSSESSION_CHANGE: u32 = 0x02B1;

/// `WM_WTSSESSION_CHANGE`'s `wparam` for a lock and its end.
const WTS_SESSION_LOCK: usize = 7;
const WTS_SESSION_UNLOCK: usize = 8;

/// The app changes place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AppMove {
    /// `HostCore::foreground(false)`.
    ToBackground,
    /// `HostCore::foreground(true)`.
    ToFront,
}

/// What keeps the app in the background now.
#[derive(Debug, Default)]
pub(crate) struct Background {
    minimized: bool,
    locked: bool,
}

impl Background {
    /// A shown window in an unlocked session.
    pub(crate) fn new() -> Background {
        Background::default()
    }

    /// Takes one message, and gives the move it makes: `None` for a message that says nothing
    /// about the background, and for one that changes nothing, such as a lock while minimised.
    pub(crate) fn message(&mut self, msg: u32, wparam: usize, lparam: isize) -> Option<AppMove> {
        let was = self.is_background();
        match (msg, wparam) {
            (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => self.locked = true,
            (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK) => self.locked = false,
            _ => self.minimized = size(msg, wparam, lparam)? == SizeChange::Minimized,
        }
        match (was, self.is_background()) {
            (false, true) => Some(AppMove::ToBackground),
            (true, false) => Some(AppMove::ToFront),
            _ => None,
        }
    }

    fn is_background(&self) -> bool {
        self.minimized || self.locked
    }
}
