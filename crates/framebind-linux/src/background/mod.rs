//! Decides when the app is in the background, and masks its window then.
//!
//! The app is in the background while the compositor says the window is `suspended`, while the
//! session is locked, and, if the app asked for it (`AppConfig::mask_on_focus_loss`), while another
//! window has the keyboard.
//!
//! Lockers do not always announce the end of a lock, one started by `loginctl lock-session` for
//! example. A lock screen takes all input, so a keyboard focus or a press in the window ends the
//! lock here. A press may also have been on its way before the lock screen came. If the keyboard
//! had not left the window yet, its next leave counts as the lock again, once.
//!
//! The masked frame is drawn more than once. The first one is dropped if the frame before it is not
//! known to be shown (`crate::wayland::frames`), and the compositor would then keep the last frame
//! with the secrets on it.

use framebind_host::driver::{Configure, Driver, ShellInput};
use framebind_host::surface::SurfaceWindow;
use framebind_render::backend::MAX_PURGE_PRESENTS;

#[cfg(test)]
mod tests;

/// One tick for the frame the move could not show, and one for each further buffer that may hold an
/// older frame.
pub(crate) const MAX_MASKED_TICKS: u32 = 1 + MAX_PURGE_PRESENTS;

/// An event that can move the app to the background or back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlaceEvent {
    /// `xdg_toplevel`'s `suspended` state.
    Suspended(bool),
    /// What the bus says of the session.
    SessionLocked(bool),
    /// Whether the window has the keyboard.
    Focused(bool),
    /// The seat lost its keyboard, so the focus did not go to another window.
    KeyboardGone,
    /// A key, a button or a finger was pressed in the window.
    Pressed,
}

/// Replaces the `suspended` of `asked` with what the driver has. Otherwise the configure would
/// change it first, and [`Driver::set_background`] would neither mask nor wipe.
pub(crate) fn in_its_place<W: SurfaceWindow, I: ShellInput>(
    mut asked: Configure,
    driver: &Driver<W, I>,
) -> Configure {
    asked.suspended = driver.is_suspended();
    asked
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AppMove {
    ToBackground,
    ToFront,
}

#[derive(Debug, Default)]
pub(crate) struct Background {
    suspended: bool,
    locked: bool,
    /// Whether the window was without the keyboard at any time since the lock.
    left_since_lock: bool,
    /// A press ended the lock before the keyboard left, so the lock screen may still come.
    lock_may_follow: bool,
    /// Counts only with `masks_on_focus_loss`.
    unfocused: bool,
    masks_on_focus_loss: bool,
    /// How many more ticks draw the masked frame.
    masked_ticks: u32,
}

impl Background {
    /// A window that never had the keyboard has not lost it.
    pub(crate) fn new(masks_on_focus_loss: bool) -> Background {
        Background {
            masks_on_focus_loss,
            ..Background::default()
        }
    }

    /// Returns the move that `event` causes, if any.
    pub(crate) fn happened(&mut self, event: PlaceEvent) -> Option<AppMove> {
        let was = self.is_background();
        match event {
            PlaceEvent::Suspended(suspended) => self.suspended = suspended,
            PlaceEvent::SessionLocked(locked) => {
                self.locked = locked;
                self.left_since_lock = self.unfocused;
                self.lock_may_follow = false;
            }
            PlaceEvent::Focused(true) => {
                self.unfocused = false;
                // A lock screen keeps the keyboard until the session is unlocked.
                self.locked = false;
            }
            PlaceEvent::Focused(false) => {
                self.unfocused = true;
                self.left_since_lock = true;
                self.locked |= std::mem::take(&mut self.lock_may_follow);
            }
            PlaceEvent::KeyboardGone => self.unfocused = false,
            PlaceEvent::Pressed => {
                self.lock_may_follow |= self.locked && !self.left_since_lock;
                self.locked = false;
            }
        }
        match (was, self.is_background()) {
            (false, true) => {
                self.masked_ticks = MAX_MASKED_TICKS;
                Some(AppMove::ToBackground)
            }
            (true, false) => {
                self.masked_ticks = 0;
                Some(AppMove::ToFront)
            }
            _ => None,
        }
    }

    /// Counts a tick and returns whether it draws the masked frame again.
    pub(crate) fn take_masked_tick(&mut self) -> bool {
        let due = self.wants_masked_tick();
        self.masked_ticks = self.masked_ticks.saturating_sub(1);
        due
    }

    pub(crate) fn wants_masked_tick(&self) -> bool {
        self.masked_ticks > 0
    }

    fn is_background(&self) -> bool {
        self.suspended || self.locked || (self.masks_on_focus_loss && self.unfocused)
    }
}
