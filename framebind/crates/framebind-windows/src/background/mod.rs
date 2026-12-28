//! When the app counts as in the background: while its window is minimised or the session is
//! locked, and on a lost focus only for an app that asked for it (`AppConfig::mask_on_focus_loss`).
//! A covered window does not count.

use crate::messages::window::{SizeChange, WA_INACTIVE, WM_ACTIVATE, size};

#[cfg(test)]
mod tests;

/// Windows sends it only to a window registered with `WTSRegisterSessionNotification`.
pub(crate) const WM_WTSSESSION_CHANGE: u32 = 0x02B1;

const WTS_SESSION_LOCK: usize = 7;
const WTS_SESSION_UNLOCK: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AppMove {
    ToBackground,
    ToFront,
}

#[derive(Debug, Default)]
pub(crate) struct Background {
    minimized: bool,
    locked: bool,
    /// Counts only with `masks_on_focus_loss`.
    inactive: bool,
    masks_on_focus_loss: bool,
}

impl Background {
    pub(crate) fn new() -> Background {
        Background::default()
    }

    /// Changes the rule and keeps what was recorded.
    pub(crate) fn set_focus_rule(&mut self, masks_on_focus_loss: bool) {
        self.masks_on_focus_loss = masks_on_focus_loss;
    }

    #[cfg(test)]
    pub(crate) fn with_focus_rule(masks_on_focus_loss: bool) -> Background {
        Background {
            masks_on_focus_loss,
            ..Background::default()
        }
    }

    /// Records one message. `None` when the app does not change place, such as for a lock while
    /// minimised.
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
