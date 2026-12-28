//! The sessions of the writes. Each call that needs one has it to itself, and it serves a later
//! call only after a whole response.
//!
//! A request that ends while its connection is being made does not end that connection. WinHTTP can
//! finish it and keep it in the session's pool, where the next write finds a connection that nobody
//! reported to it. So the session is closed with such a request, and its pool with it.

use std::sync::{Mutex, MutexGuard, PoisonError};

use framebind_plugin_https::platform::{ErrorCode, MAX_CONCURRENCY};

/// As many as calls run at once.
const MAX_SPARE_SESSIONS: usize = 8;

const _: () = assert!(MAX_SPARE_SESSIONS == MAX_CONCURRENCY);

/// The sessions no call uses, at most [`MAX_SPARE_SESSIONS`]. The last one that came back is used
/// first, so calls one after the other share one.
pub(crate) struct WriteSessions<S> {
    spare: Mutex<Vec<S>>,
}

impl<S> WriteSessions<S> {
    pub(crate) fn new(first: S) -> WriteSessions<S> {
        WriteSessions {
            spare: Mutex::new(vec![first]),
        }
    }

    /// A session for one call: a spare one, or one from `open`.
    ///
    /// # Errors
    ///
    /// The error of `open`.
    pub(crate) fn take(&self, open: impl FnOnce() -> Result<S, ErrorCode>) -> Result<S, ErrorCode> {
        let spare = self.lock().pop();
        spare.map_or_else(open, Ok)
    }

    /// Ends a call that had `session`, if it needed one. Its requests must be closed. After a whole
    /// response the session is kept for a later call, and after any other end it is closed.
    pub(crate) fn end(&self, session: Option<S>, ended: Result<(), ErrorCode>) {
        let Some(session) = session else {
            return;
        };
        let mut spare = self.lock();
        if ended.is_ok() && spare.len() < MAX_SPARE_SESSIONS {
            spare.push(session);
            return;
        }
        // Closing calls WinHTTP, so the lock is free here.
        drop(spare);
        drop(session);
    }

    #[cfg(test)]
    pub(crate) fn spares(&self) -> usize {
        self.lock().len()
    }

    /// A poisoned lock is taken over: only a push or a pop runs under it.
    fn lock(&self) -> MutexGuard<'_, Vec<S>> {
        self.spare.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
