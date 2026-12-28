//! Combines what several programs say about the session's lock.
//!
//! No single source works on every desktop, so the host listens to all of them:
//!
//! - `systemd-logind` on the system bus: the session's `Lock` and `Unlock` signals, and
//!   `LockedHint`, which the lock screens of GNOME and KDE set.
//! - The screen saver's `ActiveChanged` on the session bus, under the names of KDE
//!   (`org.freedesktop.ScreenSaver`) and GNOME (`org.gnome.ScreenSaver`).
//!
//! Where a sandbox hides these names the host does not learn of a lock.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LockSource {
    Logind,
    FreedesktopScreenSaver,
    GnomeScreenSaver,
    /// The system bus is lost, so `logind`'s state is unknown. A source of its own, so its end does
    /// not undo what another one said.
    LostBus,
}

impl LockSource {
    const fn bit(self) -> u8 {
        match self {
            LockSource::Logind => 1,
            LockSource::FreedesktopScreenSaver => 1 << 1,
            LockSource::GnomeScreenSaver => 1 << 2,
            LockSource::LostBus => 1 << 3,
        }
    }
}

/// The sources that say locked, one bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SessionLocks(u8);

impl SessionLocks {
    /// Returns what to tell the app. A lock is always passed on, even a repeated one, because the
    /// user's input may have ended the last one. An unlock is passed on once no source says locked.
    pub(crate) fn says(&mut self, source: LockSource, locked: bool) -> Option<bool> {
        if locked {
            self.0 |= source.bit();
            return Some(true);
        }
        let before = self.0;
        self.0 &= !source.bit();
        (before != 0 && self.0 == 0).then_some(false)
    }
}
