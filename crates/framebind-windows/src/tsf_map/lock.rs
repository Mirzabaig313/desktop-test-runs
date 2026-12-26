//! Which lock a text service holds on the store, the one asynchronous lock that may wait, and
//! the app's own changes, held back until no lock is held.
//!
//! A sink call can come back into the store before it returns. So the bookkeeping makes none: it
//! answers what the shell does next, and the shell calls the sink after it gave back its borrow
//! of this book and of the host's state. `RequestLock` in the shell is:
//!
//! 1. [`LockBook::request`]; for [`LockAnswer::Granted`] call the sink's `OnLockGranted`;
//! 2. [`LockBook::release`]; while it gives a lock, the one that waited, call `OnLockGranted` for
//!    it and release again;
//! 3. [`LockBook::take_notices`] with the text's length then, and the sink calls it names.
//!
//! Each edit of the text service is told with [`LockBook::service_changed`], and each change of
//! the app's own with [`LockBook::app_changed`].

use std::fmt;

use super::{E_INVALIDARG, S_OK, TS_E_SYNCHRONOUS, TS_S_ASYNC, TextChange};

/// `RequestLock`'s flags. Read and write together are `TS_LF_READWRITE`; there is no write
/// alone.
const TS_LF_SYNC: u32 = 0x1;
const TS_LF_READ: u32 = 0x2;
const TS_LF_READWRITE: u32 = 0x6;

/// The most asynchronous lock requests that wait for the lock held now. A text service asks for
/// one to write after it read; a further one is refused.
pub(crate) const MAX_QUEUED_LOCK_GRANTS: usize = 1;

/// The most locks one `RequestLock` grants before it returns, its own among them. Each grant may
/// ask for the next, so without a bound a text service that always asks again holds the UI
/// thread. In the last grant a request is refused; the count starts again with the next
/// `RequestLock` outside a lock.
pub(crate) const MAX_LOCK_GRANTS_PER_REQUEST: usize = 16;

/// A lock on the store's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lock {
    Read,
    ReadWrite,
}

impl Lock {
    /// Whether the holder may change the text and the selection.
    pub(crate) fn can_write(self) -> bool {
        self == Lock::ReadWrite
    }
}

/// The answer to a lock request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LockAnswer {
    /// Granted, and held from now on.
    Granted(Lock),
    /// It waits: granted when the lock held now is released.
    Queued,
    /// A synchronous request while a lock is held, or an asynchronous one while another waits or
    /// in the last grant of a `RequestLock`.
    Refused,
    /// The flags name no lock.
    BadFlags,
}

impl LockAnswer {
    /// The `HRESULT` `RequestLock` returns, and the one it writes to `phrSession`. For a granted
    /// lock the second is what `OnLockGranted` returned, so this one only stands in for it.
    pub(crate) fn result_codes(self) -> (i32, i32) {
        match self {
            LockAnswer::Granted(_) => (S_OK, S_OK),
            LockAnswer::Queued => (S_OK, TS_S_ASYNC),
            LockAnswer::Refused => (S_OK, TS_E_SYNCHRONOUS),
            LockAnswer::BadFlags => (E_INVALIDARG, E_INVALIDARG),
        }
    }
}

/// A change the app made on its own, with no call of the text service behind it.
///
/// Its `Debug` prints the kind only.
#[derive(Clone, Copy)]
pub(crate) enum Change {
    /// The text, which was `old_len` UTF-16 units long before. The app does not say which part
    /// changed, so it is the whole text.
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

/// The whole text was replaced: `OnTextChange` with a start of 0, the old end and the new end.
/// `old_len` is the length the text service knows, and `new_len` the one the text has now.
///
/// Its `Debug` prints no length.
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

/// The sink calls the app's changes owe, at most one of each, in this order: `OnTextChange`,
/// `OnSelectionChange`, `OnLayoutChange`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Notices {
    pub(crate) text: Option<WholeTextChange>,
    pub(crate) selection: bool,
    pub(crate) layout: bool,
}

/// The store's lock bookkeeping (module docs).
///
/// Its `Debug` prints no length.
#[derive(Default)]
pub(crate) struct LockBook {
    held: Option<Lock>,
    queued: [Option<Lock>; MAX_QUEUED_LOCK_GRANTS],
    /// The locks granted since the last `RequestLock` outside a lock.
    grants: usize,
    /// The length the text service knows, while a change of the app's text is owed.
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
    /// The lock held now.
    pub(crate) fn held(&self) -> Option<Lock> {
        self.held
    }

    /// `RequestLock` with `flags`: granted at once with no lock held. Inside a lock a
    /// synchronous request is refused, since waiting for the lock's holder, which is the caller,
    /// would never end; an asynchronous one waits while there is room and a grant is left
    /// ([`MAX_LOCK_GRANTS_PER_REQUEST`]).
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

    /// `OnLockGranted` returned: the lock ends, and the one that waited, if any, is held from
    /// now on and returned.
    pub(crate) fn release(&mut self) -> Option<Lock> {
        self.held = self.queued[0].take();
        self.queued.rotate_left(1);
        self.grants += usize::from(self.held.is_some());
        self.held
    }

    /// Notes a change the app made on its own. Several changes of one kind make one notice; two
    /// text changes make one from the first's old length.
    pub(crate) fn app_changed(&mut self, change: Change) {
        match change {
            Change::Text { old_len } => {
                self.known_len.get_or_insert(old_len);
            }
            Change::Selection => self.selection_owed = true,
            Change::Layout => self.layout_owed = true,
        }
    }

    /// Notes a change the text service made itself, which it is not told. While a text change of
    /// the app's is owed, the length the service knows moves by its own change.
    pub(crate) fn service_changed(&mut self, change: TextChange) {
        if let Some(known_len) = &mut self.known_len {
            *known_len = (*known_len + change.new_end).saturating_sub(change.old_end);
        }
    }

    /// The sink calls to make now, each owed change once, for a text of `len` units. `None` with
    /// nothing owed, and while a lock is held: the changes then wait for the release.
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
