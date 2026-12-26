//! When the app is in the background on Windows (desktop spec §14.6): while its window is
//! minimised or the session is locked. A covered window is not, and one that lost the focus only
//! for an app that asked for it (`AppConfig::mask_on_focus_loss`).
//!
//! The shell carries a [`AppMove`] out with `HostCore::foreground`, which masks, wipes and purges;
//! on the return it also asks the clip policy (`ClipPolicy::returned`).

use crate::messages::window::{SizeChange, WM_ACTIVATE, size};

#[cfg(test)]
mod tests;

/// The session changed: `wparam` says how. It comes to a window registered with
/// `WTSRegisterSessionNotification`.
pub(crate) const WM_WTSSESSION_CHANGE: u32 = 0x02B1;

/// `WM_WTSSESSION_CHANGE`'s `wparam` for a lock and its end.
const WTS_SESSION_LOCK: usize = 7;
const WTS_SESSION_UNLOCK: usize = 8;

/// `WM_ACTIVATE`'s `wparam` low word for a window that is deactivated.
const WA_INACTIVE: u16 = 0;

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
    /// Deactivated, which counts only with `masks_on_focus_loss`.
    inactive: bool,
    masks_on_focus_loss: bool,
}

impl Background {
    /// A shown window in an unlocked session.
    pub(crate) fn new() -> Background {
        Background::default()
    }

    /// Sets the focus rule alone: what was recorded (minimised, locked, deactivated) stays.
    pub(crate) fn set_focus_rule(&mut self, masks_on_focus_loss: bool) {
        self.masks_on_focus_loss = masks_on_focus_loss;
    }

    /// As [`Background::new`], and the window's deactivation is a move to the background too
    /// when `masks_on_focus_loss`.
    #[cfg(test)]
    pub(crate) fn with_focus_rule(masks_on_focus_loss: bool) -> Background {
        Background {
            masks_on_focus_loss,
            ..Background::default()
        }
    }

    /// Takes one message, and gives the move it makes: `None` for a message that says nothing
    /// about the background, and for one that changes nothing, such as a lock while minimised.
    pub(crate) fn message(&mut self, msg: u32, wparam: usize, lparam: isize) -> Option<AppMove> {
        let was = self.is_background();
        match (msg, wparam) {
            (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => self.locked = true,
            (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK) => self.locked = false,
            (WM_ACTIVATE, _) => self.inactive = (wparam & 0xFFFF) as u16 == WA_INACTIVE,
            _ => self.minimized = size(msg, wparam, lparam)? == SizeChange::Minimized,
        }
        match (was, self.is_background()) {
            (false, true) => Some(AppMove::ToBackground),
            (true, false) => Some(AppMove::ToFront),
            _ => None,
        }
    }

    fn is_background(&self) -> bool {
        self.minimized || self.locked || (self.masks_on_focus_loss && self.inactive)
    }
}
