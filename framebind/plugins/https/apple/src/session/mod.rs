//! The engine's session on Apple systems: one `NSURLSession` per half, its delegate and the
//! bundle's allowed hosts.
//!
//! A task is made, mapped and resumed under the session's lock, which the close takes too, so a
//! start never reaches an invalidated session. The session's lock is taken before the task map's,
//! and the delegate takes the task map's alone. No [`CallEvents`] code runs under either.
//!
//! A Rust thread has no autorelease pool, so the pool thread and the control thread each wrap their
//! Objective-C calls in one.

mod config;
mod delegate;
mod request;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_plugin_https::platform::TaskSpec;
use framebind_text::unwind::drop_panic_payload;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_foundation::{NSBundle, NSString, NSURLSession, NSURLSessionDataTask};

use crate::engine::{CallEvents, Session, SessionOpener, StartError, TaskHandle};
use crate::half::ALLOWED_HOSTS_INFO_KEY;
use delegate::Delegate;

pub(crate) enum Trust {
    /// The system's evaluation, with its host-name check.
    System,
    /// The test-only trust for one host and port, the system's for every other.
    #[cfg(framebind_lab)]
    Anchor(crate::lab_anchor::LabAnchor),
}

struct Live {
    task: Retained<NSURLSessionDataTask>,
    events: Arc<CallEvents>,
}

pub(crate) struct Shared {
    tasks: Mutex<HashMap<u64, Live>>,
    trust: Arc<Trust>,
}

impl Shared {
    fn events(&self, id: u64) -> Option<Arc<CallEvents>> {
        lock(&self.tasks)
            .get(&id)
            .map(|live| Arc::clone(&live.events))
    }

    /// Takes task `id` out of the map at its end. The platform's task drops after the lock.
    fn take(&self, id: u64) -> Option<Arc<CallEvents>> {
        let live = lock(&self.tasks).remove(&id)?;
        Some(live.events)
    }
}

/// `Debug` shows whether it is open and the count of running tasks.
pub(crate) struct NsSession {
    /// `None` after the close.
    session: Mutex<Option<Retained<NSURLSession>>>,
    shared: Arc<Shared>,
}

impl NsSession {
    /// Opens a session that runs at most `concurrency` connections per host.
    ///
    /// # Errors
    ///
    /// [`StartError::PlatformStores`] when the opened session's cookie store, URL cache or
    /// credential store reads back other than nil.
    pub(crate) fn open(concurrency: usize, trust: Arc<Trust>) -> Result<NsSession, StartError> {
        let shared = Arc::new(Shared {
            tasks: Mutex::new(HashMap::new()),
            trust,
        });
        let configuration = config::configuration(concurrency);
        let queue = config::delegate_queue();
        let delegate = Delegate::new(Arc::clone(&shared));
        // SAFETY: the delegate's methods take the arguments the session delegate protocols declare
        // (`delegate.rs`), and the queue is serial. The session keeps both until it is invalidated,
        // by `close` or `drop`.
        let session = unsafe {
            NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
                &configuration,
                Some(ProtocolObject::from_ref(&*delegate)),
                Some(&queue),
            )
        };
        if config::holds_stores(&session.configuration()) {
            session.invalidateAndCancel();
            return Err(StartError::PlatformStores);
        }
        Ok(NsSession {
            session: Mutex::new(Some(session)),
            shared,
        })
    }

    #[cfg(test)]
    fn inner(&self) -> Option<Retained<NSURLSession>> {
        lock(&self.session).clone()
    }
}

impl Session for NsSession {
    fn start(&self, task: TaskSpec, events: Arc<CallEvents>) -> Result<TaskHandle, StartError> {
        autoreleasepool(|_| {
            let request = request::build(task)?;
            let open = lock(&self.session);
            // The close invalidates the session under this lock, so a closed one makes no task.
            let session = open.as_ref().ok_or(StartError::Failed)?;
            let task = session.dataTaskWithRequest(&request);
            let id = u64::try_from(task.taskIdentifier()).map_err(|_| StartError::Failed)?;
            let live = Live {
                task: Retained::clone(&task),
                events,
            };
            // Mapped before the resume, so that the task's first event finds its state.
            let replaced = lock(&self.shared.tasks).insert(id, live);
            task.resume();
            drop(replaced);
            Ok(TaskHandle(id))
        })
    }

    fn cancel(&self, task: &TaskHandle) {
        let found = lock(&self.shared.tasks)
            .get(&task.0)
            .map(|live| Retained::clone(&live.task));
        if let Some(task) = found {
            autoreleasepool(|_| task.cancel());
        }
    }

    /// Cancels every task. The session releases its delegate once the tasks ended.
    fn close(&self) {
        let session = lock(&self.session).take();
        if let Some(session) = session {
            autoreleasepool(|_| session.invalidateAndCancel());
        }
    }
}

impl Drop for NsSession {
    /// A session that is not invalidated would never release its delegate.
    fn drop(&mut self) {
        self.close();
    }
}

impl fmt::Debug for NsSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NsSession")
            .field("open", &lock(&self.session).is_some())
            .field("running", &lock(&self.shared.tasks).len())
            .finish()
    }
}

pub(crate) fn opener() -> SessionOpener {
    opener_with(Trust::System)
}

#[cfg(framebind_lab)]
pub(crate) fn anchored_opener(anchor: crate::lab_anchor::LabAnchor) -> SessionOpener {
    opener_with(Trust::Anchor(anchor))
}

/// Makes a session and reads its configuration back. It must do nothing that can stall, as the
/// close waits on it.
fn opener_with(trust: Trust) -> SessionOpener {
    let trust = Arc::new(trust);
    Box::new(move |concurrency| {
        let session = autoreleasepool(|_| NsSession::open(concurrency, Arc::clone(&trust)))?;
        Ok(Arc::new(session) as Arc<dyn Session>)
    })
}

/// `None` when the main bundle has no [`ALLOWED_HOSTS_INFO_KEY`] or its value is not a string.
pub(crate) fn info_plist_hosts() -> Option<String> {
    autoreleasepool(|_| {
        let key = NSString::from_str(ALLOWED_HOSTS_INFO_KEY);
        let value = NSBundle::mainBundle().objectForInfoDictionaryKey(&key)?;
        let text = value.downcast::<NSString>().ok()?;
        Some(text.to_string())
    })
}

/// `None` after a panic in `body`, which must not unwind into the platform's frames.
fn guarded<T>(body: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => Some(value),
        Err(payload) => {
            drop_panic_payload(payload);
            None
        }
    }
}

/// Compares in place, with no Rust copy of the text. `isEqualToString:` is not used, as some
/// strings on macOS 27.3 (those `NSURL` returns) declare its result as `B`, which objc2's debug
/// check refuses.
fn text_is(string: &NSString, expected: &str) -> bool {
    autoreleasepool(|pool| {
        // SAFETY: `pool` is the innermost pool, which this closure opens and in which it opens no
        // other. The slice is used only inside it.
        let text = unsafe { string.to_str(pool) };
        text == expected
    })
}

fn same_text(left: &NSString, right: &NSString) -> bool {
    autoreleasepool(|pool| {
        // SAFETY: `pool` is the innermost pool when the slice is taken, and the slice is used only
        // inside it. The pool `text_is` opens is nested in it.
        let right = unsafe { right.to_str(pool) };
        text_is(left, right)
    })
}

/// A poisoned lock is taken over: no code of the app or the engine runs under any of them, and each
/// change under one is one assignment.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
