//! Whether the session is locked, from what the bus says. Three programs say it, and none on every
//! desktop, so the host listens to all of them ([`LockSource`]):
//!
//! - `systemd-logind`, on the system bus: the session's `Lock` and `Unlock` signals, which are asks
//!   (`loginctl lock-session`, an idle daemon), and its `LockedHint`, which GNOME's and KDE's lock
//!   screens set;
//! - the screen saver's `ActiveChanged` on the session bus, under the name KDE's lock screen has
//!   (`org.freedesktop.ScreenSaver`) and under GNOME's (`org.gnome.ScreenSaver`).
//!
//! Nothing here is asked at start: the app shows nothing then. After a bus was lost the hint and the
//! screen savers are asked once (`super::session`), and the loss itself ends no lock. A sandbox that hides these names
//! leaves the host without a word on the lock, as a desktop with none of the three does.

/// Who said whether the session is locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LockSource {
    Logind,
    FreedesktopScreenSaver,
    GnomeScreenSaver,
    /// Nobody: the system bus was lost, so what `logind` would say is not known. It has a bit of its
    /// own, so that its end undoes no other's word.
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

/// Which sources say that the session is locked now, one bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SessionLocks(u8);

impl SessionLocks {
    /// `source` says that the session is `locked` or not. What the app is told: every lock, also a
    /// repeated one, since the user's input may have ended the last one for the app; and an unlock
    /// once no source says locked any more, so that one program's word does not undo another's.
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
