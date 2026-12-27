//! When the app is in the background on Linux, and what its window shows meanwhile.
//!
//! It is there while the compositor says that it does not repaint the window (`xdg_toplevel`'s
//! `suspended`: minimised, on another workspace, or covered, as each compositor sees it) and while
//! the session is locked. A window that lost the keyboard's focus is there only for an app that
//! asked for it (`AppConfig::mask_on_focus_loss`).
//!
//! **The end of a lock.** The bus says when the session is locked (`crate::dbus`), and not always
//! when it is unlocked: a locker that `loginctl lock-session` started says nothing. A lock screen
//! takes every input, so the keyboard that comes to the window, and a press in it, both say that
//! the lock is over. That also brings back an app that was told of a lock no locker answered. A
//! press can have been on its way when the lock was told, before the lock screen came: when the
//! keyboard had not left the window since, its next leave counts as the lock, once.
//!
//! **What the window shows.** The move draws a frame with the secrets masked. No present may wait
//! for a window nobody is shown, so the frame source drops that frame when the one before it is
//! not known to be shown (`crate::wayland::frames`), and the compositor would keep the last frame,
//! secrets revealed. So the first ticks after the move draw the masked frame again, one present
//! each, which also puts it in the place of the older frames in the window's other buffers. A
//! window that is not repainted gives no tick, and costs nothing.

use framebind_host::driver::{Configure, Driver, ShellInput};
use framebind_host::host::AccessibilitySync;
use framebind_host::surface::SurfaceWindow;
use framebind_render::backend::MAX_PURGE_PRESENTS;

#[cfg(test)]
mod tests;

/// How many ticks after a move to the background draw the masked frame: one for the frame the
/// move could not show, and one for each further buffer the renderer's purge reaches elsewhere.
pub(crate) const MAX_MASKED_TICKS: u32 = 1 + MAX_PURGE_PRESENTS;

/// What happened that can change the app's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlaceEvent {
    /// The compositor suspended the window, or repaints it again.
    Suspended(bool),
    /// The session was locked or unlocked, as the bus says.
    SessionLocked(bool),
    /// The keyboard came to the window, or left it.
    Focused(bool),
    /// The seat has no keyboard any more: the focus it took with it is not lost to another window.
    KeyboardGone,
    /// A key, a button or a finger was pressed in the window.
    Pressed,
}

/// `asked` with the place the driver has. A configure that brings a new one must not tell the
/// driver itself: [`Driver::set_background`] would then find it told and neither mask nor wipe.
pub(crate) fn in_its_place<W: SurfaceWindow, I: ShellInput, A: AccessibilitySync>(
    mut asked: Configure,
    driver: &Driver<W, I, A>,
) -> Configure {
    asked.suspended = driver.is_suspended();
    asked
}

/// The app changes place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AppMove {
    ToBackground,
    ToFront,
}

/// What keeps the app in the background now.
#[derive(Debug, Default)]
pub(crate) struct Background {
    suspended: bool,
    locked: bool,
    /// The keyboard has been away from the window at some time since the lock was told.
    left_since_lock: bool,
    /// A press ended the lock though the keyboard had not left: perhaps the lock screen is to come.
    lock_may_follow: bool,
    /// The keyboard left the window, which counts only with `masks_on_focus_loss`.
    unfocused: bool,
    masks_on_focus_loss: bool,
    /// The ticks that still draw the masked frame.
    masked_ticks: u32,
}

impl Background {
    /// A shown window in an unlocked session. With `masks_on_focus_loss` the keyboard's leave is a
    /// move to the background too; a window it has not come to yet has not lost it.
    pub(crate) fn new(masks_on_focus_loss: bool) -> Background {
        Background {
            masks_on_focus_loss,
            ..Background::default()
        }
    }

    /// Takes one event, and gives the move it makes: `None` for one that changes nothing, such as
    /// a lock while the window is suspended.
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
                // A lock screen has the keyboard until the session is unlocked.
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

    /// Whether a tick that came now draws the masked frame again, counting it.
    pub(crate) fn take_masked_tick(&mut self) -> bool {
        let due = self.wants_masked_tick();
        self.masked_ticks = self.masked_ticks.saturating_sub(1);
        due
    }

    /// Whether the next tick draws the masked frame: the shell asks for one then.
    pub(crate) fn wants_masked_tick(&self) -> bool {
        self.masked_ticks > 0
    }

    fn is_background(&self) -> bool {
        self.suspended || self.locked || (self.masks_on_focus_loss && self.unfocused)
    }
}
