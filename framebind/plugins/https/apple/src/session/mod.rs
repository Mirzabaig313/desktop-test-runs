//! The engine's session on Apple systems: one `NSURLSession` per half, its delegate and the
//! bundle's allowed hosts.
//!
//! The session is ephemeral, with no cookie store, URL cache or credential store
//! ([`config`]), and its delegate ([`delegate`]) runs on a serial queue of the half's own. A
//! task is made, mapped and resumed under the session's lock, which the close takes too, so a
//! start never reaches an invalidated session; a task's events reach its [`CallEvents`] through
//! the task map.
//!
//! Locks: the session's lock, then the task map's, in that order only; the delegate takes the
//! task map's alone. No [`CallEvents`] code runs under either. The pool thread and the control
//! thread each wrap their Objective-C calls in an autorelease pool, since a Rust thread has no
//! pool of its own.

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

/// How the session answers a server-trust challenge.
pub(crate) enum Trust {
    /// The system's evaluation, with its host-name check.
    System,
    /// The test-only trust for one host and port, the system's for every other.
    #[cfg(feature = "lab-anchor")]
    Anchor(crate::lab_anchor::LabAnchor),
}

/// A task that has not ended: the platform's task, for a cancel, and its call's state.
struct Live {
    task: Retained<NSURLSessionDataTask>,
    events: Arc<CallEvents>,
}

/// What the session and its delegate share: the running tasks by identifier, and the trust.
pub(crate) struct Shared {
    tasks: Mutex<HashMap<u64, Live>>,
    trust: Arc<Trust>,
}

impl Shared {
    /// The state of task `id`, if it has not ended.
    fn events(&self, id: u64) -> Option<Arc<CallEvents>> {
        lock(&self.tasks)
            .get(&id)
            .map(|live| Arc::clone(&live.events))
    }

    /// Takes task `id` out of the map, at its end; the platform's task drops after the lock.
    fn take(&self, id: u64) -> Option<Arc<CallEvents>> {
        let live = lock(&self.tasks).remove(&id)?;
        Some(live.events)
    }
}

/// The half's `NSURLSession`, from its open to the close. `Debug` shows whether it is open and
/// the count of running tasks.
pub(crate) struct NsSession {
    /// The session until the close; `None` after it.
    session: Mutex<Option<Retained<NSURLSession>>>,
    shared: Arc<Shared>,
}

impl NsSession {
    /// Opens a session that runs at most `concurrency` connections per host.
    ///
    /// # Errors
    ///
    /// [`StartError::PlatformStores`] when the opened session's cookie store, URL cache or
    /// credential store reads back other than nil; the session is invalidated first.
    pub(crate) fn open(concurrency: usize, trust: Arc<Trust>) -> Result<NsSession, StartError> {
        let shared = Arc::new(Shared {
            tasks: Mutex::new(HashMap::new()),
            trust,
        });
        let configuration = config::configuration(concurrency);
        let queue = config::delegate_queue();
        let delegate = Delegate::new(Arc::clone(&shared));
        // SAFETY: the delegate is an object of `Delegate`, whose methods take the arguments the
        // session delegate protocols declare (`delegate.rs`), and the queue is serial; the
        // session keeps both until it is invalidated, by `close` or `drop`.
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

    /// The session, while it is open.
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
            // The close invalidates the session under this lock: a closed one makes no task.
            let session = open.as_ref().ok_or(StartError::Failed)?;
            let task = session.dataTaskWithRequest(&request);
            let id = u64::try_from(task.taskIdentifier()).map_err(|_| StartError::Failed)?;
            let live = Live {
                task: Retained::clone(&task),
                events,
            };
            // Mapped before the resume, so the task's first event finds its state.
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

    /// Cancels every task (each ends with the cancel code) and lets go of the session, which
    /// lets go of its delegate once the tasks ended.
    fn close(&self) {
        let session = lock(&self.session).take();
        if let Some(session) = session {
            autoreleasepool(|_| session.invalidateAndCancel());
        }
    }
}

impl Drop for NsSession {
    /// A session dropped without its close is invalidated, so it lets go of its delegate.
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

/// The opener of a half with the system's trust.
pub(crate) fn opener() -> SessionOpener {
    opener_with(Trust::System)
}

/// The opener of a half with the test-only trust `anchor`.
#[cfg(feature = "lab-anchor")]
pub(crate) fn anchored_opener(anchor: crate::lab_anchor::LabAnchor) -> SessionOpener {
    opener_with(Trust::Anchor(anchor))
}

/// Opens an [`NsSession`] with `trust` given the half's concurrency. It makes the session and
/// reads its configuration back, and nothing that can stall, since the close waits on it.
fn opener_with(trust: Trust) -> SessionOpener {
    let trust = Arc::new(trust);
    Box::new(move |concurrency| {
        let session = autoreleasepool(|_| NsSession::open(concurrency, Arc::clone(&trust)))?;
        Ok(Arc::new(session) as Arc<dyn Session>)
    })
}

/// The main bundle's value of [`ALLOWED_HOSTS_INFO_KEY`]: `None` when it has no such key or the
/// value is not a string.
pub(crate) fn info_plist_hosts() -> Option<String> {
    autoreleasepool(|_| {
        let key = NSString::from_str(ALLOWED_HOSTS_INFO_KEY);
        let value = NSBundle::mainBundle().objectForInfoDictionaryKey(&key)?;
        let text = value.downcast::<NSString>().ok()?;
        Some(text.to_string())
    })
}

/// Runs `body`, a delegate method's own code, catching a panic so it never unwinds into the
/// platform's frames (guideline 53); `None` after a panic, whose payload is dropped here.
fn guarded<T>(body: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => Some(value),
        Err(payload) => {
            drop_panic_payload(payload);
            None
        }
    }
}

/// Whether a Foundation string holds `expected`, its text read in place (`UTF8String`) with no
/// Rust copy. `isEqualToString:` is not sent: some strings on macOS 27.3 (those `NSURL` returns)
/// declare its result as `B`, which objc2's debug check of a `c` result refuses.
fn text_is(string: &NSString, expected: &str) -> bool {
    autoreleasepool(|pool| {
        // SAFETY: `pool` is the innermost pool, which this closure opens and in which it opens
        // no other, and the slice is compared and let go inside it.
        let text = unsafe { string.to_str(pool) };
        text == expected
    })
}

/// Whether two Foundation strings hold the same text, read as [`text_is`] reads it.
fn same_text(left: &NSString, right: &NSString) -> bool {
    autoreleasepool(|pool| {
        // SAFETY: `pool` is the innermost pool when the slice is taken, and the slice is used
        // only inside it (the pool `text_is` opens is nested in it).
        let right = unsafe { right.to_str(pool) };
        text_is(left, right)
    })
}

/// Locks one of the session's mutexes. A poisoned lock is recovered: no code of the app or of
/// the engine runs under any of them, and each change under one is one assignment.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
