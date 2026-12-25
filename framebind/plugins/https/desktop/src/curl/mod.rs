//! The system's libcurl, loaded at run time, as the half's [`Transfer`]: the loaded library for
//! the process, and the easy handles one half keeps between its calls.
//!
//! Each running call has a handle of its own, on its own pool thread; an idle one waits in the
//! half's list, with its open connections and TLS sessions, for the next call. Nothing is shared
//! between handles.

mod easy;
mod library;

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use framebind_plugin_https::platform::{ErrorCode, TaskSpec};

use crate::curl_rules::load::{Unavailable, load};
use crate::curl_rules::settings::{header_lines, settings, url_text};
use crate::engine::{Exchange, Stack, Transfer};
use easy::Easy;
use library::{Library, System};

/// The certificate a measure build trusts for one server.
#[cfg(feature = "lab-anchor")]
type Anchor = Option<crate::lab_anchor::LabAnchor>;
/// None: a build without the feature `lab-anchor` trusts the system's roots only.
#[cfg(not(feature = "lab-anchor"))]
type Anchor = Option<std::convert::Infallible>;

/// The process's libcurl, loaded and initialised by the first half made, with its version's number, or why
/// there is none.
static LIBRARY: OnceLock<Result<(Library, u32), Unavailable>> = OnceLock::new();

/// The client of a half that runs `concurrency` calls at once.
pub(crate) fn stack(concurrency: usize, anchor: Anchor) -> Stack {
    match LIBRARY.get_or_init(|| load(&System)) {
        Ok((library, version)) => Stack::Ready(Arc::new(CurlTransfer {
            library: *library,
            version: *version,
            concurrency,
            anchor,
            idle: Mutex::new(Some(Vec::new())),
        })),
        Err(Unavailable::KeyLog) => Stack::KeyLog,
        Err(Unavailable::Missing) => Stack::Missing,
    }
}

struct CurlTransfer {
    library: Library,
    /// The library's version, read once at the load.
    version: u32,
    concurrency: usize,
    #[cfg_attr(
        not(feature = "lab-anchor"),
        expect(dead_code, reason = "always `None` without the feature")
    )]
    anchor: Anchor,
    /// The handles no call uses, at most `concurrency`; `None` once the host closed.
    idle: Mutex<Option<Vec<Easy>>>,
}

impl CurlTransfer {
    /// A handle for one call: an idle one, or a new one.
    fn take(&self) -> Option<Easy> {
        let kept = lock(&self.idle).as_mut().and_then(Vec::pop);
        kept.or_else(|| Easy::new(self.library))
    }

    /// Keeps `easy` for the next call, unless the host closed.
    fn give_back(&self, easy: Easy) {
        let mut idle = lock(&self.idle);
        let refused = match idle.as_mut() {
            Some(kept) if kept.len() < self.concurrency => {
                kept.push(easy);
                None
            }
            _ => Some(easy),
        };
        drop(idle);
        // Its connections close here, with the lock let go.
        drop(refused);
    }

    /// The only root for the server of `task`, in PEM; `None` leaves the system's roots.
    #[cfg(feature = "lab-anchor")]
    fn only_root(&self, task: &TaskSpec) -> Option<Vec<u8>> {
        self.anchor.as_ref()?.pem_for(&task.host, task.port)
    }

    /// The system's roots.
    #[cfg(not(feature = "lab-anchor"))]
    #[expect(clippy::unused_self, reason = "the twin with the feature reads it")]
    fn only_root(&self, _task: &TaskSpec) -> Option<Vec<u8>> {
        None
    }
}

impl Transfer for CurlTransfer {
    fn perform(&self, task: &TaskSpec, exchange: &mut Exchange<'_>) -> Result<(), ErrorCode> {
        let url = url_text(task)?;
        let lines = header_lines(task)?;
        let root = self.only_root(task);
        let table = settings(task, url.as_c_str(), self.version, root.as_deref());
        let mut easy = self.take().ok_or(ErrorCode::Io)?;
        let ended = easy.send(&table, &lines, exchange);
        // From 8.16.0 to 8.19.0 a handle whose request ended during a name lookup waits for the
        // lookup when it is cleaned up. So a handle is kept only after a whole response, when no
        // lookup runs; any other is cleaned up here, on the pool thread, never by `close`.
        if ended.is_ok() {
            self.give_back(easy);
        }
        ended
    }

    /// Closes the idle handles' connections, whose sockets do not block. No idle handle has a name
    /// lookup running (`perform` keeps none that could), so nothing here waits for one. A running
    /// call's handle goes when the call ends.
    fn close(&self) {
        let idle = lock(&self.idle).take();
        drop(idle);
    }
}

/// Locks the idle list. A poisoned lock is recovered: only a push, a pop and a take run under it.
fn lock(mutex: &Mutex<Option<Vec<Easy>>>) -> MutexGuard<'_, Option<Vec<Easy>>> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
