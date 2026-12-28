//! The store's lock, a lock request that waits for it, and the notices of the app's own changes,
//! which wait too.
//!
//! A call of the sink can come back into the store before it returns. So this book makes no calls
//! and only answers what to do next. The caller drops its borrow first and then calls the sink.

use std::fmt;

use super::{E_INVALIDARG, S_OK, TS_E_SYNCHRONOUS, TS_S_ASYNC, TextChange};

/// `RequestLock`'s flags. There is no lock for writing alone.
const TS_LF_SYNC: u32 = 0x1;
pub(crate) const TS_LF_READ: u32 = 0x2;
pub(crate) const TS_LF_READWRITE: u32 = 0x6;

/// Requests that can wait for the current lock. One is enough for a text service that reads first
/// and then wants to write.
pub(crate) const MAX_QUEUED_LOCK_GRANTS: usize = 1;

/// Most locks that one `RequestLock` grants before it returns. Each grant may ask for the next, so
/// without a limit a text service could keep the UI thread forever.
pub(crate) const MAX_LOCK_GRANTS_PER_REQUEST: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lock {
    Read,
    ReadWrite,
}

impl Lock {
    pub(crate) fn can_write(self) -> bool {
        self == Lock::ReadWrite
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LockAnswer {
    /// Held from now on.
    Granted(Lock),
    /// Granted when the current lock is released.
    Queued,
    /// A lock is held and the request is synchronous, another one waits, or
    /// [`MAX_LOCK_GRANTS_PER_REQUEST`] is reached.
    Refused,
    /// The flags name no lock.
    BadFlags,
}

impl LockAnswer {
    /// The result of `RequestLock`, and the one it writes to `phrSession`. For a granted lock the
    /// caller uses the result of `OnLockGranted` as the second.
    pub(crate) fn result_codes(self) -> (i32, i32) {
        match self {
            LockAnswer::Granted(_) => (S_OK, S_OK),
            LockAnswer::Queued => (S_OK, TS_S_ASYNC),
            LockAnswer::Refused => (S_OK, TS_E_SYNCHRONOUS),
            LockAnswer::BadFlags => (E_INVALIDARG, E_INVALIDARG),
        }
    }
}

/// A change the app made on its own. `Debug` prints the kind only.
#[derive(Clone, Copy)]
pub(crate) enum Change {
    /// `old_len` is the length before the change, in UTF-16 units. The app does not say which part
    /// changed, so all of it counts.
    Text {
        old_len: usize,
    },
    Selection,
    /// Where the text is on the screen.
    Layout,
}

impl fmt::Debug for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Change::Text { .. } => f.debug_struct("Text").finish_non_exhaustive(),
            Change::Selection => f.write_str("Selection"),
            Change::Layout => f.write_str("Layout"),
        }
    }
}

/// The whole text was replaced. `old_len` is the length the text service knows. `Debug` prints no
/// length.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct WholeTextChange {
    pub(crate) old_len: usize,
    pub(crate) new_len: usize,
}

impl fmt::Debug for WholeTextChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WholeTextChange").finish_non_exhaustive()
    }
}

/// The sink calls to make, in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Notices {
    pub(crate) text: Option<WholeTextChange>,
    pub(crate) selection: bool,
    pub(crate) layout: bool,
}

/// `Debug` prints no length.
#[derive(Default)]
pub(crate) struct LockBook {
    held: Option<Lock>,
    queued: [Option<Lock>; MAX_QUEUED_LOCK_GRANTS],
    /// Since the last `RequestLock` made outside a lock.
    grants: usize,
    /// The length the text service knows, while a change of the text is owed.
    known_len: Option<usize>,
    selection_owed: bool,
    layout_owed: bool,
}

impl fmt::Debug for LockBook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LockBook")
            .field("held", &self.held)
            .field("queued", &self.queued)
            .finish_non_exhaustive()
    }
}

impl LockBook {
    pub(crate) fn held(&self) -> Option<Lock> {
        self.held
    }

    /// `RequestLock`. While a lock is held a synchronous request is refused: it would wait for its
    /// own caller. An asynchronous one waits if there is room.
    pub(crate) fn request(&mut self, flags: u32) -> LockAnswer {
        let lock = match flags & !TS_LF_SYNC {
            TS_LF_READ => Lock::Read,
            TS_LF_READWRITE => Lock::ReadWrite,
            _ => return LockAnswer::BadFlags,
        };
        if self.held.is_none() {
            self.held = Some(lock);
            self.grants = 1;
            return LockAnswer::Granted(lock);
        }
        let grants_left = self.grants < MAX_LOCK_GRANTS_PER_REQUEST;
        let room = self.queued.iter_mut().find(|waiting| waiting.is_none());
        match room {
            Some(room) if flags & TS_LF_SYNC == 0 && grants_left => {
                *room = Some(lock);
                LockAnswer::Queued
            }
            _ => LockAnswer::Refused,
        }
    }

    /// `OnLockGranted` has returned. Returns the waiting lock, which is held from now on.
    pub(crate) fn release(&mut self) -> Option<Lock> {
        self.held = self.queued[0].take();
        self.queued.rotate_left(1);
        self.grants += usize::from(self.held.is_some());
        self.held
    }

    /// Records a change of the app's own. Several changes of one kind make one notice.
    pub(crate) fn app_changed(&mut self, change: Change) {
        match change {
            Change::Text { old_len } => {
                self.known_len.get_or_insert(old_len);
            }
            Change::Selection => self.selection_owed = true,
            Change::Layout => self.layout_owed = true,
        }
    }

    /// Records an edit of the text service itself. It needs no notice, but it moves the length that
    /// the service knows.
    pub(crate) fn service_changed(&mut self, change: TextChange) {
        if let Some(known_len) = &mut self.known_len {
            *known_len = (*known_len + change.new_end).saturating_sub(change.old_end);
        }
    }

    /// Takes the notices for a text of `len` units. `None` when nothing is owed and while a lock is
    /// held.
    pub(crate) fn take_notices(&mut self, len: usize) -> Option<Notices> {
        if self.held.is_some() {
            return None;
        }
        let notices = Notices {
            text: self.known_len.take().map(|old_len| WholeTextChange {
                old_len,
                new_len: len,
            }),
            selection: std::mem::take(&mut self.selection_owed),
            layout: std::mem::take(&mut self.layout_owed),
        };
        (notices != Notices::default()).then_some(notices)
    }
}
