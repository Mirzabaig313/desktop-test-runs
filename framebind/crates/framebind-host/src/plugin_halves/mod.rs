//! Runs plugins' platform halves written in Rust ([`PlatformHalf`]).
//!
//! A router sends each message to the half of its channel, or where [`ShellPlugins`] says if there
//! is none. Each half has its own pool of threads (`pool.rs`), and one control thread runs every
//! half's other hooks (`control.rs`). Messages are checked against the half's own channel first,
//! and every payload that is refused gets wiped.
//!
//! A reply or event wakes the host once: `owed` is set after the bridge has queued the value, and
//! the hook runs only if it was not set already. A delivery clears `owed` before it empties the
//! bridge's inbox. A value is therefore either delivered with that inbox or causes a new wake, and
//! none is lost.
//!
//! The locks of the pools, the control thread and the wake are never held together, nor with a lock
//! of the bridge or of a token.

mod control;
mod pool;

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_core::plugin::{
    Channel, HalfEvents, MAX_HALF_THREADS, NativeSide, Outgoing, PlatformHalf, PluginBridge,
    PluginError,
};
use framebind_text::unwind::drop_panic_payload;
use zeroize::Zeroize;

use crate::app_config::PlatformHalves;
use crate::host::Log;
use crate::plugin_native::{QueueNative, cut};
pub(crate) use control::CloseEnd;
use control::{Control, Job};
pub use pool::HALF_KEEP_ALIVE_MS;
use pool::{Cancelled, Pool};

/// Where the messages of a channel without a platform half go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShellPlugins {
    /// To the plugin queue, which the shell drains (Android's Kotlin plugins).
    Queue,
    /// Nowhere. A call is answered [`PluginError::Missing`], and anything else is dropped.
    None,
}

/// The longest that a host's close waits for the halves' `close()`, in milliseconds. Long enough
/// for a half to take something off the screen, short enough not to delay a quit.
pub const MAX_HALF_CLOSE_WAIT_MS: u32 = 500;

pub(crate) const CLOSE_LATE_LINE: &str = "plugin_half_close=late";

pub(crate) const CLOSE_REFUSED_LINE: &str = "plugin_half_close=refused";

const REFUSED_DUPLICATE: &str = "plugin_half_refused=duplicate";
const REFUSED_CONCURRENCY: &str = "plugin_half_refused=concurrency";
const REFUSED_TOO_MANY: &str = "plugin_half_refused=too_many";
const REFUSED_PANICKED: &str = "plugin_half_refused=panicked";

/// Routes the messages of an app with platform halves.
pub(crate) struct Halves {
    link: Arc<Link>,
    /// For channels without a half. `None` with [`ShellPlugins::None`].
    queue: Option<Arc<QueueNative>>,
    /// At most `MAX_PLATFORM_HALVES`, one per channel.
    entries: Vec<Entry>,
    control: Control,
}

struct Entry {
    channel: Channel,
    pool: Pool,
}

/// What replies and events of the halves reach. It holds no half.
struct Link {
    bridge: PluginBridge,
    closed: AtomicBool,
    wake: WakeSlot,
    #[cfg(test)]
    after_reply: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

struct WakeSlot {
    /// Locked only to clone or replace the `Arc`.
    hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    owed: AtomicBool,
}

impl Halves {
    /// Checks the `registered` halves and starts the router. Each refusal is logged as a fixed
    /// line, then the number of halves. `queue` takes the channels without a half. Idle threads end
    /// after `keep_alive`.
    pub(crate) fn new(
        bridge: PluginBridge,
        queue: Option<Arc<QueueNative>>,
        registered: PlatformHalves,
        log: &Log,
        keep_alive: Duration,
    ) -> Halves {
        let link = Arc::new(Link {
            bridge,
            closed: AtomicBool::new(false),
            wake: WakeSlot {
                hook: Mutex::new(None),
                owed: AtomicBool::new(false),
            },
            #[cfg(test)]
            after_reply: Mutex::new(None),
        });
        let asked = registered
            .halves
            .len()
            .saturating_add(registered.past_bound);
        let mut entries: Vec<Entry> = Vec::with_capacity(registered.halves.len());
        for half in registered.halves {
            let Some((channel, concurrency)) = declared(half.as_ref()) else {
                log(REFUSED_PANICKED);
                drop_half(half);
                continue;
            };
            if entries.iter().any(|e| e.channel.name() == channel.name()) {
                log(REFUSED_DUPLICATE);
                drop_half(half);
            } else if !(1..=MAX_HALF_THREADS).contains(&concurrency) {
                log(REFUSED_CONCURRENCY);
                drop_half(half);
            } else {
                let pool = Pool::new(half, channel, Arc::clone(&link), concurrency, keep_alive);
                entries.push(Entry { channel, pool });
            }
        }
        for _ in 0..registered.past_bound {
            log(REFUSED_TOO_MANY);
        }
        if asked > 0 {
            log(&format!("plugin_halves={}", entries.len()));
        }
        Halves {
            link,
            queue,
            entries,
            control: Control::new(keep_alive),
        }
    }

    /// Does not allocate.
    fn entry(&self, channel: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.channel.name() == channel)
    }

    /// Call it on the UI thread before the app takes the bridge's inbox.
    pub(crate) fn clear_owed(&self) {
        self.link.wake.owed.store(false, Ordering::SeqCst);
    }

    /// Sets the wake hook. If a wake is owed already, the hook runs at once.
    pub(crate) fn set_wake(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        let old = lock(&self.link.wake.hook).replace(Arc::clone(&hook));
        drop(old);
        if self.link.wake.owed.load(Ordering::SeqCst) {
            hook();
        }
    }

    /// Closes the halves after the bridge has closed. Later replies and events are wiped and
    /// dropped. The control thread runs `cancel` for each running call, `unrun` for each queued one
    /// and then every half's `close`. This waits for no thread.
    pub(crate) fn close(&self) {
        if self.link.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let hook = lock(&self.link.wake.hook).take();
        drop(hook);
        let mut last = Vec::new();
        let mut unrun = Vec::new();
        for entry in &self.entries {
            let pool = &entry.pool;
            let closed = pool.close();
            let cancels = closed.running.into_iter();
            last.extend(cancels.map(|id| Job::Cancel(Arc::clone(pool.half()), id)));
            let queued = closed.queued.into_iter();
            unrun.extend(queued.map(|call| Job::Unrun(Box::new(pool.hand_over_unrun(call)))));
        }
        // Before the first close, since a slow one must not delay what another half's app asked for
        // last.
        last.extend(unrun);
        let closes = self
            .entries
            .iter()
            .map(|e| Job::Close(Arc::clone(e.pool.half())));
        last.extend(closes);
        self.control.close(last);
    }

    /// [`Halves::close`], then waits up to `bound` until the control thread has run every job. It
    /// does not wait for running calls.
    pub(crate) fn close_and_wait(&self, bound: Duration) -> CloseEnd {
        self.close();
        self.control.wait_until_ended(bound)
    }

    /// Checks a call against the half's channel and queues it. A refused payload is wiped.
    fn call(&self, entry: &Entry, id: u64, method: u32, sensitive: bool, payload: &mut Vec<u8>) {
        // The flag comes first, as in the Kotlin bridge: if the two sides disagree on it, no other
        // error may say anything about the call.
        let refusal = if sensitive != entry.channel.is_sensitive() {
            Some(PluginError::BadMessage)
        } else if payload.len() > entry.channel.message_limit() {
            Some(PluginError::TooLarge)
        } else {
            None
        };
        if let Some(error) = refusal {
            payload.zeroize();
            self.link.reply(id, Err(error));
            return;
        }
        entry.pool.push(id, method, std::mem::take(payload));
    }

    /// Cancels a call. A queued one never reaches the half. For a running one the control thread
    /// runs `cancel`.
    fn cancel(&self, entry: &Entry, id: u64) {
        match entry.pool.cancel(id) {
            Cancelled::Running => self
                .control
                .push(Job::Cancel(Arc::clone(entry.pool.half()), id)),
            Cancelled::Queued | Cancelled::Unknown => {}
        }
    }

    fn listen(&self, entry: &Entry) {
        let link = Arc::clone(&self.link);
        let channel = entry.channel;
        let events = HalfEvents::new(Arc::new(move |event, payload| {
            link.emit(channel, event, payload);
        }));
        let half = Arc::clone(entry.pool.half());
        self.control.push(Job::Listen(half, events));
    }

    /// Handles a message for a channel without a half.
    fn without_half(&self, mut message: Outgoing) {
        if let Some(queue) = &self.queue {
            queue.send(message);
            return;
        }
        if let Outgoing::Call { id, payload, .. } = &mut message {
            let id = *id;
            payload.zeroize();
            drop(message);
            self.link.reply(id, Err(PluginError::Missing));
        }
    }
}

impl NativeSide for Halves {
    fn send(&self, mut message: Outgoing) {
        let entry = match &message {
            Outgoing::Call { channel, .. }
            | Outgoing::Cancel { channel, .. }
            | Outgoing::Listen { channel }
            | Outgoing::Unlisten { channel } => self.entry(channel),
            _ => None,
        };
        let Some(entry) = entry else {
            self.without_half(message);
            return;
        };
        match &mut message {
            Outgoing::Call {
                id,
                method,
                sensitive,
                payload,
                ..
            } => self.call(entry, *id, *method, *sensitive, payload),
            Outgoing::Cancel { id, .. } => self.cancel(entry, *id),
            Outgoing::Listen { .. } => self.listen(entry),
            Outgoing::Unlisten { .. } => self
                .control
                .push(Job::Unlisten(Arc::clone(entry.pool.half()))),
            _ => {}
        }
    }
}

impl Drop for Halves {
    fn drop(&mut self) {
        self.close();
    }
}

impl fmt::Debug for Halves {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Halves")
            .field("halves", &self.entries.len())
            .field("queue", &self.queue.is_some())
            .field("closed", &self.link.closed.load(Ordering::SeqCst))
            .field("control", &self.control)
            .finish_non_exhaustive()
    }
}

impl Link {
    /// Answers a call, and wakes the UI thread if a callback waits.
    fn reply(&self, id: u64, result: Result<Vec<u8>, PluginError>) {
        if self.bridge.reply(id, result) {
            self.ask_wake();
        }
    }

    /// Passes a half's reply on. After the close it is wiped. One over `limit` becomes `TooLarge`,
    /// and a long error message is cut. The bridge checks it against the app's own channel again.
    fn answer(&self, id: u64, mut result: Result<Vec<u8>, PluginError>, limit: usize) {
        if self.closed.load(Ordering::SeqCst) {
            wipe_result(&mut result);
            return;
        }
        if result.as_ref().is_ok_and(|bytes| bytes.len() > limit) {
            wipe_result(&mut result);
            result = Err(PluginError::TooLarge);
        }
        if let Err(PluginError::Plugin { message, .. }) = &mut result {
            *message = cut(std::mem::take(message));
        }
        if self.bridge.reply(id, result) {
            #[cfg(test)]
            self.at_seam();
            self.ask_wake();
        }
    }

    /// Passes a half's event on. It is wiped after the close or if it is over the half's limit.
    fn emit(&self, channel: Channel, event: u32, mut payload: Vec<u8>) {
        if self.closed.load(Ordering::SeqCst) || payload.len() > channel.message_limit() {
            payload.zeroize();
            return;
        }
        if self.bridge.event(channel.name(), event, payload) {
            self.ask_wake();
        }
    }

    /// Runs the hook if no wake is owed yet. The hook runs without the slot's lock.
    fn ask_wake(&self) {
        if self.wake.owed.swap(true, Ordering::SeqCst) {
            return;
        }
        let hook = lock(&self.wake.hook).clone();
        if let Some(hook) = hook {
            hook();
        }
    }
}

/// Reads the half's channel and concurrency once. `None` if that panics.
fn declared(half: &dyn PlatformHalf) -> Option<(Channel, usize)> {
    match catch_unwind(AssertUnwindSafe(|| (half.channel(), half.concurrency()))) {
        Ok(declared) => Some(declared),
        Err(panic) => {
            drop_panic_payload(panic);
            None
        }
    }
}

/// The half's `Drop` is plugin code, so a panic is caught.
fn drop_half(half: Arc<dyn PlatformHalf>) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(move || drop(half))) {
        drop_panic_payload(panic);
    }
}

fn wipe_result(result: &mut Result<Vec<u8>, PluginError>) {
    if let Ok(bytes) = result {
        bytes.zeroize();
    }
}

/// A poisoned lock is safe to use: no plugin code runs under these locks.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
impl Link {
    fn at_seam(&self) {
        let seam = lock(&self.after_reply).clone();
        if let Some(seam) = seam {
            seam();
        }
    }
}

#[cfg(test)]
impl Halves {
    fn pool(&self, channel: &str) -> &Pool {
        &self.entry(channel).expect("a half on the channel").pool
    }

    fn control(&self) -> &Control {
        &self.control
    }

    /// Runs `seam` when a close finds the control thread live, before it waits.
    pub(crate) fn seam_in_close_wait(&self, seam: impl Fn() + Send + Sync + 'static) {
        self.control.seam_in_close_wait(seam);
    }

    /// Runs `seam` after a half's reply is queued and before its wake.
    fn seam_after_reply(&self, seam: impl Fn() + Send + Sync + 'static) {
        *lock(&self.link.after_reply) = Some(Arc::new(seam));
    }
}

#[cfg(test)]
mod tests;
