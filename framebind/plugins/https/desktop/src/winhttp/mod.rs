//! WinHTTP, the system's own HTTPS client, as the half's [`Transfer`]: its sessions, and one
//! request at a time on each pool thread.
//!
//! Every call of WinHTTP is made on the pool thread of its request; WinHTTP's own threads only
//! report through the callback in `request`, which closes a write that is about to go out on a kept
//! connection or a second time. A cancel and the close never touch a request: they
//! wake its pool thread, which closes the request and returns. The sessions
//! are closed by whoever lets go of them last, the host's close or the last request; a write's own
//! is closed with it unless it got a whole response (`write_sessions`).

mod handle;
mod request;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_plugin_https::platform::{ErrorCode, TaskSpec};
use windows::Win32::Networking::WinHttp;
use windows::core::PCWSTR;

use crate::engine::{Exchange, Stack, Transfer};
use crate::winhttp_rules::settings::{
    Connections, is_get, keeps_connection, looks_for_a_new_connection, set_session,
};
use crate::winhttp_rules::steps::run_task;
use crate::winhttp_rules::write_sessions::WriteSessions;
use handle::{Handle, windows_build};
use request::{Request, knows_marks};

/// The client of a half. It opens nothing until a request passed its checks.
pub(crate) fn stack() -> Stack {
    Stack::Ready(Arc::new(WinHttpTransfer::new()))
}

struct WinHttpTransfer {
    slot: Mutex<Slot>,
}

/// The half's sessions.
enum Slot {
    /// No request asked for them yet.
    Unopened,
    Open(Arc<Sessions>),
    /// The host closed.
    Closed,
}

/// The last mark given to a request, over every half of the process.
static MARKS: AtomicU64 = AtomicU64::new(0);

/// The WinHTTP sessions of a half.
struct Sessions {
    /// Open for the half's life.
    reads: Handle,
    /// The sessions of every method but `GET`, on every Windows, and of a `GET`'s second try. No
    /// request of theirs asks for a connection that stays open.
    writes: WriteSessions<Handle>,
    /// What keeps a write off the connections the reads leave open.
    ways: Connections,
}

impl Sessions {
    fn open() -> Result<Sessions, ErrorCode> {
        let (reads, reads_apart) = open_session()?;
        let (writes, writes_apart) = open_session()?;
        let ways = Connections {
            has_own_pools: reads_apart && writes_apart,
            has_marks: knows_marks(&writes),
            build: windows_build(),
        };
        Ok(Sessions {
            reads,
            writes: WriteSessions::new(writes),
            ways,
        })
    }

    /// One more session for writes, as the first one is.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::Io`] when it does not open, or has no pool of its own where the first one has:
    /// nothing else keeps a write apart there.
    fn open_for_a_write(&self) -> Result<Handle, ErrorCode> {
        let (session, has_own_pool) = open_session()?;
        if self.ways.has_own_pools && !has_own_pool {
            return Err(ErrorCode::Io);
        }
        Ok(session)
    }

    /// The request of `task` in `session`, ready to send. One `on_new`, a `GET` that goes out a
    /// second time, asks for a new connection and keeps none, as a write does. On a Windows where
    /// nothing keeps sessions apart it can still get one that another user of WinHTTP left open.
    fn request(
        &self,
        session: &Handle,
        task: &TaskSpec,
        on_new: bool,
    ) -> Result<Request, ErrorCode> {
        let mark = self
            .ways
            .has_marks
            .then(|| MARKS.fetch_add(1, Ordering::Relaxed).wrapping_add(1));
        let keeps = !on_new && keeps_connection(task, self.ways);
        let request = Request::open(session, task, keeps, mark)?;
        if looks_for_a_new_connection(task, self.ways) {
            request.progress().needs_a_new_connection();
        }
        Ok(request)
    }
}

/// A session with its options set, and whether its pool of connections is its own.
///
/// `WINHTTP_FLAG_SECURE_DEFAULTS` first: with it "WinHttp will require use of TLS 1.2 or newer" and
/// "TLS fallback will be disabled" (the `WinHttpOpen` page), and which versions from 1.2 on there
/// are is Windows' own choice. The half never asks for TLS 1.3 by name. A Windows that does not
/// know the flag refuses the call, and gets a session for TLS 1.2 alone.
fn open_session() -> Result<(Handle, bool), ErrorCode> {
    let bounded = open_with(WinHttp::WINHTTP_FLAG_SECURE_DEFAULTS);
    let is_bounded = bounded.is_some();
    let session = bounded
        .or_else(|| open_with(WinHttp::WINHTTP_FLAG_ASYNC))
        .ok_or(ErrorCode::Io)?;
    let has_own_pool = set_session(is_bounded, |setting| session.set(setting))?;
    Ok((session, has_own_pool))
}

/// A session opened with `flags`, both of whose values here make it asynchronous.
fn open_with(flags: u32) -> Option<Handle> {
    // SAFETY: no agent, so WinHTTP sends no `User-Agent`; the proxy's name and bypass are null, as
    // the page asks for every access type but a named proxy.
    let session = unsafe {
        WinHttp::WinHttpOpen(
            PCWSTR::null(),
            WinHttp::WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            flags,
        )
    };
    Handle::new(session)
}

const _: () = assert!(
    WinHttp::WINHTTP_FLAG_SECURE_DEFAULTS & WinHttp::WINHTTP_FLAG_ASYNC
        == WinHttp::WINHTTP_FLAG_ASYNC
);

impl WinHttpTransfer {
    fn new() -> WinHttpTransfer {
        WinHttpTransfer {
            slot: Mutex::new(Slot::Unopened),
        }
    }

    /// The half's sessions, opened by the first request. They open with the lock let go, so the
    /// close never waits for WinHTTP here; of two opened at once one stays.
    fn sessions(&self) -> Result<Arc<Sessions>, ErrorCode> {
        match &*self.lock() {
            Slot::Open(sessions) => return Ok(Arc::clone(sessions)),
            Slot::Closed => return Err(ErrorCode::Io),
            Slot::Unopened => {}
        }
        let opened = Arc::new(Sessions::open()?);
        let mut slot = self.lock();
        let kept = match &*slot {
            Slot::Unopened => {
                *slot = Slot::Open(Arc::clone(&opened));
                Ok(Arc::clone(&opened))
            }
            Slot::Open(sessions) => Ok(Arc::clone(sessions)),
            Slot::Closed => Err(ErrorCode::Io),
        };
        // Before `opened` drops: sessions that were not kept close with the lock let go.
        drop(slot);
        kept
    }

    /// Locks the slot. A poisoned lock is recovered: only a look and a swap run under it.
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Transfer for WinHttpTransfer {
    fn perform(&self, task: &TaskSpec, exchange: &mut Exchange<'_>) -> Result<(), ErrorCode> {
        // Both outlive the requests, which `run_task` drops.
        let sessions = self.sessions()?;
        let mut own = None;
        let ended = run_task(task, exchange, |is_again| {
            let session = if is_again || !is_get(task) {
                &*own.insert(sessions.writes.take(|| sessions.open_for_a_write())?)
            } else {
                &sessions.reads
            };
            let request = sessions.request(session, task, is_again)?;
            let progress = request.progress();
            Ok((request, progress))
        });
        sessions.writes.end(own, ended);
        ended
    }

    /// Lets go of the sessions. With no request running they close here, with the lock let go;
    /// else with the last request.
    fn close(&self) {
        let old = std::mem::replace(&mut *self.lock(), Slot::Closed);
        drop(old);
    }
}

#[cfg(test)]
mod tests;
