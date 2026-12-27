//! Plugins' platform halves written in Rust
//! ([`PlatformHalf`]), and the native side that routes
//! each message by its channel's name: to the channel's half when the app registered one
//! ([`AppConfig::platform_half`](crate::AppConfig::platform_half)), else where
//! [`ShellPlugins`] says. Hosts reach it through
//! [`HostCore::with_shell_plugins`](crate::host::HostCore::with_shell_plugins).
//!
//! Each half has its own pool of `framebind-plugin` threads (`pool.rs`), and one
//! `framebind-plugin-control` thread per host runs every half's cancel, listen, unlisten and
//! close (`control.rs`). The router's own work in [`NativeSide::send`], on whichever thread made
//! the call, is host code only: a check, a push, or an answer to the bridge.
//!
//! Every message is checked against the half's own channel before the half sees it: a flag that
//! differs from its own is refused `BadMessage`, a payload over its limit `TooLarge`, a full
//! queue `Busy`, each payload wiped. A reply over the half's limit becomes `TooLarge`, a plugin
//! error message is cut to `MAX_ERROR_MESSAGE_CHARS`, and an event over the limit is dropped.
//!
//! The wake. A reply or event that leaves a UI callback waiting asks the host's wake hook for
//! one delivery: `owed` is swapped to true after the bridge queued the value (under the
//! bridge's lock), and the hook runs only when it was false, on the replying thread, with no
//! lock held. A delivery stores false before it takes the bridge's inbox (under the same
//! lock). So a value queued after a take is followed by a swap after the store, which sees
//! false and wakes, and a value queued before the take is delivered by it: no wake is lost,
//! and at worst one is spare. The flag and the bridge's inbox are not changed in one critical
//! section, since the inbox is the bridge's; the two orders above stand in for it.
//!
//! Locks: each pool's lock, the control thread's lock and the wake slot's lock are never held
//! together, nor with the bridge's lock or a token's lock.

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

/// Where a channel with no platform half goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShellPlugins {
    /// To the plugin queue, which the shell's pump drains (Android's Kotlin plugins).
    Queue,
    /// Nowhere: a call is answered [`PluginError::Missing`] at once, its payload wiped; a
    /// cancel, listen or unlisten is dropped.
    None,
}

/// The longest a host's close waits for the platform halves' `close()` to have run, in
/// milliseconds ([`HostCore::close_plugins`](crate::host::HostCore::close_plugins)). It covers a
/// half that takes something of its own off the screen, and holds a quit no longer.
pub const MAX_HALF_CLOSE_WAIT_MS: u32 = 500;

/// The fixed log line of a close that did not see the control thread end in time.
pub(crate) const CLOSE_LATE_LINE: &str = "plugin_half_close=late";

/// The fixed log line of a close whose control thread the OS refused.
pub(crate) const CLOSE_REFUSED_LINE: &str = "plugin_half_close=refused";

/// The fixed log lines of a refused half: no channel name, no count.
const REFUSED_DUPLICATE: &str = "plugin_half_refused=duplicate";
const REFUSED_CONCURRENCY: &str = "plugin_half_refused=concurrency";
const REFUSED_TOO_MANY: &str = "plugin_half_refused=too_many";
const REFUSED_PANICKED: &str = "plugin_half_refused=panicked";

/// The native side of an app with platform halves: routes each message by its channel's name.
pub(crate) struct Halves {
    link: Arc<Link>,
    /// The plugin queue a channel with no half goes to, with [`ShellPlugins::Queue`].
    queue: Option<Arc<QueueNative>>,
    /// At most `MAX_PLATFORM_HALVES`, one per channel name, fixed at start.
    entries: Vec<Entry>,
    control: Control,
}

/// One registered half: the channel it declared and its pool.
struct Entry {
    channel: Channel,
    pool: Pool,
}

/// What the replies and events of every half reach: the bridge, the wake, and whether the
/// host closed. Holds no half.
struct Link {
    bridge: PluginBridge,
    closed: AtomicBool,
    wake: WakeSlot,
    #[cfg(test)]
    after_reply: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

/// The host's wake hook and whether a wake is owed (see the module docs).
struct WakeSlot {
    /// Locked only to clone or replace the `Arc`.
    hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    owed: AtomicBool,
}

impl Halves {
    /// The router for `bridge`'s app: `registered`'s halves after the start checks (each
    /// refusal logged as a fixed line, then one `plugin_halves=<n>` line; no line for
    /// an app that registered none), and `queue` for the
    /// channels with no half when the shell has a plugin queue (`None`: answered `Missing`).
    /// Each pool's and the control thread's idle threads end after `keep_alive`.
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

    /// The half registered for `channel`, by a scan of at most `MAX_PLATFORM_HALVES` names
    /// with no heap operation.
    fn entry(&self, channel: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.channel.name() == channel)
    }

    /// UI thread, before the app takes the bridge's inbox: a later reply asks a wake again.
    pub(crate) fn clear_owed(&self) {
        self.link.wake.owed.store(false, Ordering::SeqCst);
    }

    /// UI thread: sets the wake hook of the halves' replies and events, replacing any earlier
    /// one, and calls it at once when a wake is owed (a reply or a `Missing` that came before
    /// any hook was set).
    pub(crate) fn set_wake(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        let old = lock(&self.link.wake.hook).replace(Arc::clone(&hook));
        drop(old);
        if self.link.wake.owed.load(Ordering::SeqCst) {
            hook();
        }
    }

    /// The host closed (after the bridge, which ended every pending call `HostGone`): later
    /// replies and events are wiped and dropped, the wake hook goes, each pool sets the flags of
    /// its running and its queued calls, and the control thread gets each running call's
    /// `cancel(id)`, then each queued call for its half's `unrun(call)`, then each half's
    /// `close()`, and ends once they ran.
    /// Waits for no thread. Idempotent.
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
        // Before the first close: a slow one keeps no half from what its app asked for last.
        last.extend(unrun);
        let closes = self
            .entries
            .iter()
            .map(|e| Job::Close(Arc::clone(e.pool.half())));
        last.extend(closes);
        self.control.close(last);
    }

    /// [`Halves::close`], then a wait of at most `bound` until the control thread ran its last
    /// job, each half's `close()` among them; no wait with no half. After [`CloseEnd::Late`] the
    /// thread is left to end on its own. A half's running calls are not waited for.
    pub(crate) fn close_and_wait(&self, bound: Duration) -> CloseEnd {
        self.close();
        self.control.wait_until_ended(bound)
    }

    /// A call on a channel with a half: checked against the half's channel, then queued on
    /// its pool. A refusal wipes the payload, whatever the flags say.
    fn call(&self, entry: &Entry, id: u64, method: u32, sensitive: bool, payload: &mut Vec<u8>) {
        // The flag first, as in the Kotlin bridge: no other answer says anything about a call
        // whose two halves disagree.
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

    /// A cancel on a channel with a half: a queued call never reaches it; a running one's
    /// `cancel(id)` goes to the control thread.
    fn cancel(&self, entry: &Entry, id: u64) {
        match entry.pool.cancel(id) {
            Cancelled::Running => self
                .control
                .push(Job::Cancel(Arc::clone(entry.pool.half()), id)),
            Cancelled::Queued | Cancelled::Unknown => {}
        }
    }

    /// The first listener on a channel with a half: its `listen` gets the events' sender.
    fn listen(&self, entry: &Entry) {
        let link = Arc::clone(&self.link);
        let channel = entry.channel;
        let events = HalfEvents::new(Arc::new(move |event, payload| {
            link.emit(channel, event, payload);
        }));
        let half = Arc::clone(entry.pool.half());
        self.control.push(Job::Listen(half, events));
    }

    /// A message on a channel with no half: forwarded to the plugin queue, or, with no queue,
    /// a call answered `Missing` (its payload wiped) and anything else dropped.
    fn without_half(&self, message: Outgoing) {
        if let Some(queue) = &self.queue {
            queue.send(message);
            return;
        }
        let mut message = message;
        if let Outgoing::Call { id, payload, .. } = &mut message {
            let id = *id;
            payload.zeroize();
            drop(message);
            self.link.reply(id, Err(PluginError::Missing));
        }
    }
}

impl NativeSide for Halves {
    /// Routes `message` by its channel's name (see the module docs). Runs on the calling
    /// thread, host code only: it never blocks on a half and never runs one.
    fn send(&self, message: Outgoing) {
        let mut message = message;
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
    /// Closes, if the host did not.
    fn drop(&mut self) {
        self.close();
    }
}

/// Counts only: no channel name, no payload.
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
    /// Answers call `id` now, and asks a wake when a UI callback waits for it.
    fn reply(&self, id: u64, result: Result<Vec<u8>, PluginError>) {
        if self.bridge.reply(id, result) {
            self.ask_wake();
        }
    }

    /// A half's reply to call `id`, whose half declares `limit`: wiped once the host closed;
    /// a payload over `limit` becomes `TooLarge` (wiped); a plugin error message is cut to
    /// `MAX_ERROR_MESSAGE_CHARS`. The bridge checks the app's own channel again.
    fn answer(&self, id: u64, result: Result<Vec<u8>, PluginError>, limit: usize) {
        let mut result = result;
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

    /// A half's event on `channel`: dropped (and wiped) once the host closed or when over the
    /// half's limit; the bridge drops it (wiped) when nobody listens.
    fn emit(&self, channel: Channel, event: u32, payload: Vec<u8>) {
        let mut payload = payload;
        if self.closed.load(Ordering::SeqCst) || payload.len() > channel.message_limit() {
            payload.zeroize();
            return;
        }
        if self.bridge.event(channel.name(), event, payload) {
            self.ask_wake();
        }
    }

    /// Calls the hook when no wake is owed yet; see the module docs. Never under a lock: the
    /// hook's `Arc` is cloned under the slot's lock, which is let go before the call.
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

/// The half's channel and concurrency, each read once, here, on the UI thread when the host
/// starts. The half's code runs in `catch_unwind`: a panic in either read gives `None` (the
/// half is refused), its payload dropped inside a second `catch_unwind`.
fn declared(half: &dyn PlatformHalf) -> Option<(Channel, usize)> {
    match catch_unwind(AssertUnwindSafe(|| (half.channel(), half.concurrency()))) {
        Ok(declared) => Some(declared),
        Err(panic) => {
            drop_panic_payload(panic);
            None
        }
    }
}

/// Drops a refused half, its `Drop` (the plugin's code) caught as its reads are.
fn drop_half(half: Arc<dyn PlatformHalf>) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(move || drop(half))) {
        drop_panic_payload(panic);
    }
}

/// Wipes a refused or late reply's bytes, whatever the channel.
fn wipe_result(result: &mut Result<Vec<u8>, PluginError>) {
    if let Ok(bytes) = result {
        bytes.zeroize();
    }
}

/// A poisoned lock is taken over: no half code and no hook runs under these locks.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
impl Link {
    /// Runs the test's seam between a reply's queueing and its wake.
    fn at_seam(&self) {
        let seam = lock(&self.after_reply).clone();
        if let Some(seam) = seam {
            seam();
        }
    }
}

#[cfg(test)]
impl Halves {
    /// The pool of the half on `channel`.
    fn pool(&self, channel: &str) -> &Pool {
        &self.entry(channel).expect("a half on the channel").pool
    }

    fn control(&self) -> &Control {
        &self.control
    }

    /// Runs `seam` each time a close finds the control thread live, before it waits for its end.
    pub(crate) fn seam_in_close_wait(&self, seam: impl Fn() + Send + Sync + 'static) {
        self.control.seam_in_close_wait(seam);
    }

    /// Runs `seam` after a half's reply is queued for the UI thread and before its wake.
    fn seam_after_reply(&self, seam: impl Fn() + Send + Sync + 'static) {
        *lock(&self.link.after_reply) = Some(Arc::new(seam));
    }
}

#[cfg(test)]
mod tests;
