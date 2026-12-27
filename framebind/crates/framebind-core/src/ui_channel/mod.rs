//! A value from any thread, delivered to the UI thread.
//!
//! [`ui_channel`] registers a receiver on the UI thread and returns a [`UiSender`], which any
//! thread may keep, clone and [send](UiSender::send) through. Each value waits in the app's
//! inbox until the next [`App::deliver_plugin`](crate::App::deliver_plugin) or
//! [`App::frame`](crate::App::frame), which runs it in the receiver's `on_value` on the UI
//! thread, after the plugin replies and events, then flushes effects once.
//!
//! A value is moved, never copied, formatted or logged: it is delivered once, handed back to
//! the sender in [`UiSendError`], or, when nothing takes it any more (its receiver's scope
//! ended, or the app was dropped), dropped once on the UI thread, where a value that wipes
//! itself in its `Drop` (a `Zeroizing` buffer) is wiped.

mod inbox;
mod pool;
#[cfg(test)]
mod tests;

use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Weak};

use crate::reactive::{CallScopes, Scope, lasting_owner, on_cleanup, owner_disposed, scope_below};
pub use inbox::MAX_INBOX_VALUES;
pub(crate) use inbox::{InboxShared, UiInbox, ui_inbox};
#[cfg(test)]
pub(crate) use pool::WorkerStep;
pub(crate) use pool::{SPAWN_KEEP_ALIVE, SpawnPool};

/// How many values may wait for one receiver between two deliveries: a send past it gets
/// [`UiSendError::Full`] with its value back, until the next delivery takes the queue. The
/// whole inbox of an app is bounded too, at [`MAX_INBOX_VALUES`] values for all its receivers
/// together.
///
/// 256 is a placeholder, large enough that a worker reporting progress does not hit it within
/// one frame, small enough that a runaway sender cannot fill the UI thread's memory.
pub const UI_CHANNEL_CAPACITY: usize = 256;

/// How many [`spawn`] jobs may run at once, each on its own pool thread.
///
/// 2 is a placeholder: enough for a short job beside a long one (a decryption beside a
/// network call), few enough that a phone's cores stay free for the UI and render threads.
pub const SPAWN_THREADS: usize = 2;

/// How many [`spawn`] jobs may wait for a pool thread; a `spawn` past it returns false.
///
/// 64 is a placeholder: far more than a screen asks for at once, and a bound on what a
/// runaway caller can queue.
pub const SPAWN_QUEUE_CAPACITY: usize = 64;

/// The sending end of a [`ui_channel`]: any thread may send values through it to the UI
/// thread.
///
/// It is `Send`, `Sync` and `Clone` for every `T: Send + 'static`, `T` that is not `Sync` or
/// `Clone` included: it only moves values in. It holds the app's inbox weakly, so it may
/// outlive its receiver's scope and the app; a send then hands the value back. `Debug` shows
/// the receiver's id only.
pub struct UiSender<T: Send + 'static> {
    inbox: Weak<InboxShared>,
    /// The receiver's id: from 1, never reused within an app; 0 for a sender closed from the
    /// start, which has no receiver.
    id: u64,
    _value: PhantomData<fn(T)>,
}

impl<T: Send + 'static> UiSender<T> {
    /// Any thread: queues `value` for the receiver's `on_value`, which runs it on the UI thread
    /// at the next delivery, never inside this call (a send from the UI thread waits too).
    /// Values from one sender, and from its clones on one thread, arrive in the order they
    /// were sent.
    ///
    /// It needs no runtime and touches no thread-local, so a plain thread that owns no scope
    /// may send. The value is moved into the inbox, never copied or logged. The inbox's lock is
    /// held only for the checks and the push, with no user code under it, so a lock poisoned
    /// by a panic elsewhere is taken over and the send carries on.
    ///
    /// The first send since the last delivery that queues a value or is refused as `Full`
    /// calls the host's wake hook ([`App::set_wake`](crate::App::set_wake)) on this thread,
    /// after letting go of the lock, so an app at rest gets a delivery; later sends before that
    /// delivery call nothing. The hook receives no value.
    ///
    /// # Panics
    ///
    /// Only when the host's wake hook panics (a broken host): a value this send queued stays
    /// queued, and one it was refused (`Full`) is dropped on this thread with the unwind; the
    /// next send calls the hook again.
    ///
    /// # Errors
    ///
    /// [`UiSendError::Closed`] with the value, when the receiver's scope ended or the app was
    /// dropped; [`UiSendError::Full`] with the value, when [`UI_CHANNEL_CAPACITY`] values wait
    /// for this receiver, or [`MAX_INBOX_VALUES`] wait in the app's inbox in all. A full queue
    /// frees at the next delivery: the value may be sent again after it.
    pub fn send(&self, value: T) -> Result<(), UiSendError<T>> {
        let Some(inbox) = self.inbox.upgrade() else {
            return Err(UiSendError::Closed(value));
        };
        inbox.push(self.id, value)
    }

    /// Any thread: whether a send would be refused as closed: the receiver's scope ended or the
    /// app was dropped.
    pub fn is_closed(&self) -> bool {
        self.inbox
            .upgrade()
            .is_none_or(|inbox| !inbox.is_open(self.id))
    }
}

impl<T: Send + 'static> Clone for UiSender<T> {
    fn clone(&self) -> UiSender<T> {
        UiSender {
            inbox: Weak::clone(&self.inbox),
            id: self.id,
            _value: PhantomData,
        }
    }
}

impl<T: Send + 'static> fmt::Debug for UiSender<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiSender").field("id", &self.id).finish()
    }
}

/// Why [`UiSender::send`] refused a value. Each variant hands the value back, untouched: it is
/// the sender's again. `Debug` shows the variant only and `Display` a fixed sentence per
/// variant, never the value; it is a [`std::error::Error`], so `?` and `expect` work on it. It
/// is non-exhaustive: a `match` outside this crate needs a wildcard arm, and
/// [`UiSendError::into_inner`] takes the value back in any arm.
#[non_exhaustive]
pub enum UiSendError<T> {
    /// The receiver runs no value any more: its scope ended, or the app was dropped.
    Closed(T),
    /// The value would pass a bound: [`UI_CHANNEL_CAPACITY`] values already wait for this
    /// receiver, or [`MAX_INBOX_VALUES`] wait in the app's inbox for all its receivers
    /// together. Both counts drop to 0 at each delivery, so a later send may succeed.
    Full(T),
}

impl<T> UiSendError<T> {
    /// The refused value, whatever the variant: it is the sender's again. A `match` outside
    /// this crate needs a wildcard arm, in which the value cannot be named; this takes it back
    /// there too, so a sensitive value can be wiped or sent again. Unless it is sent again, it
    /// drops on the thread that holds it, not on the UI thread.
    ///
    /// ```
    /// use framebind_core::{
    ///     Runtime, UI_CHANNEL_CAPACITY, UiSendError, create_scope, ui_channel,
    /// };
    ///
    /// let rt = Runtime::new();
    /// rt.enter(|| {
    ///     // Closed: the receiver's scope ended.
    ///     let scope = create_scope(None);
    ///     let gone = scope.run(|| ui_channel(|_: Vec<u8>| {}));
    ///     scope.dispose();
    ///     let mut back = match gone.send(b"secret".to_vec()) {
    ///         Ok(()) => unreachable!("the receiver is gone"),
    ///         Err(UiSendError::Full(v)) => v,
    ///         Err(refused) => refused.into_inner(),
    ///     };
    ///     assert_eq!(back, b"secret");
    ///     back.fill(0);
    ///
    ///     // Full: `UI_CHANNEL_CAPACITY` values already wait for this receiver.
    ///     let live = ui_channel(|_: Vec<u8>| {});
    ///     for _ in 0..UI_CHANNEL_CAPACITY {
    ///         live.send(Vec::new()).expect("room left");
    ///     }
    ///     let mut back = match live.send(b"secret".to_vec()) {
    ///         Ok(()) => unreachable!("the queue is full"),
    ///         Err(UiSendError::Closed(v)) => v,
    ///         Err(refused) => refused.into_inner(),
    ///     };
    ///     assert_eq!(back, b"secret");
    ///     back.fill(0);
    /// });
    /// ```
    pub fn into_inner(self) -> T {
        match self {
            UiSendError::Closed(value) | UiSendError::Full(value) => value,
        }
    }
}

impl<T> fmt::Debug for UiSendError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            UiSendError::Closed(_) => "Closed(..)",
            UiSendError::Full(_) => "Full(..)",
        })
    }
}

impl<T> fmt::Display for UiSendError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            UiSendError::Closed(_) => "the receiving scope or the app is gone",
            UiSendError::Full(_) => {
                "the UI thread's queue for this receiver or for the app is full"
            }
        })
    }
}

impl<T> std::error::Error for UiSendError<T> {}

/// UI thread, inside the runtime: registers `on_value` as a receiver and returns the sender
/// other threads use to reach it.
///
/// The receiver belongs to a new scope below the scope that owns what outlives the current
/// handler call (the current scope, or, inside a tap handler's or ticker's call, the scope the
/// handler was made in; a root scope with none), so a channel made by one tap still delivers
/// after the next. Each run of `on_value` gets a fresh call scope below it, disposed at the
/// next run, as a handler call does: the signals, effects and scopes one run makes live until
/// the next run. What a handler call lets escape to the scope it was made in escapes here to
/// the receiver's scope: an [`after`](crate::after) timer, and a channel, plugin call or
/// listener made in a run, which then lives until the receiver's scope ends, so one made per
/// value piles up. Make channels when the view is built, not per value; to tie one made in a
/// run to that run, make it inside `create_scope(None).run(..)`, a scope below the run's,
/// which ends at the next run (or dispose that scope yourself). When the receiver's scope
/// ends, the receiver goes: later sends are [`Closed`](UiSendError::Closed), and values
/// already queued for it drop at the next delivery, on the UI thread, unrun.
///
/// Made by code still running in a scope that was disposed, it registers nothing: `on_value`
/// drops at once, and the sender is closed from the start (its `Debug` shows id 0).
///
/// ```
/// use std::thread;
/// use std::time::Duration;
///
/// use framebind_core::{Signal, ui_channel};
///
/// /// Counts seconds from a thread of its own, until the screen that called it is gone.
/// fn watch_seconds(seconds: Signal<u32>) {
///     let to_ui = ui_channel(move |now| seconds.set(now));
///     thread::spawn(move || {
///         let mut now = 0;
///         while to_ui.send(now).is_ok() {
///             thread::sleep(Duration::from_secs(1));
///             now += 1;
///         }
///     });
/// }
/// ```
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn ui_channel<T: Send + 'static>(mut on_value: impl FnMut(T) + 'static) -> UiSender<T> {
    if owner_disposed() {
        return UiSender {
            inbox: Weak::new(),
            id: 0,
            _value: PhantomData,
        };
    }
    let inbox = ui_inbox();
    let scope = scope_below(lasting_owner());
    let run = Box::new(move |value: Box<dyn Any + Send>| {
        // An id has one type, so this always matches; a value that did not would drop here.
        if let Ok(value) = value.downcast::<T>() {
            on_value(*value);
        }
    });
    let id = inbox.register(scope.run(CallScopes::new), run);
    scope.run(|| on_cleanup(move || ui_inbox().unregister(id)));
    UiSender {
        inbox: Arc::downgrade(&inbox.shared),
        id,
        _value: PhantomData,
    }
}

/// The receiving scope's end of a `spawn`: disposed when its one run ends, even by a panic, so
/// the receiver is freed in the delivery that ran it.
struct DisposeOnDrop(Scope);

impl Drop for DisposeOnDrop {
    fn drop(&mut self) {
        self.0.dispose();
    }
}

/// UI thread, inside the runtime: runs `work` on a pool thread, then `done` with its result on
/// the UI thread, at the next delivery ([`App::deliver_plugin`](crate::App::deliver_plugin) or
/// [`App::frame`](crate::App::frame)). Returns false, with nothing queued and nothing
/// registered, when [`SPAWN_QUEUE_CAPACITY`] jobs already wait, when no pool thread lives and
/// the OS refuses to start one, when called by code still running in a disposed scope, or
/// once the app is being dropped; then `work` and `done` are dropped on the UI thread before
/// `spawn` returns.
///
/// `done` belongs to the scope that owns what outlives the current handler call (as a
/// [`ui_channel`]'s receiver does), and runs as a call of that scope, as a handler's call
/// does: what it makes to last (a `spawn`, an [`after`](crate::after) timer, a channel)
/// belongs to that scope and outlives `done`; the signals and effects it makes for itself end
/// with it, and an `on_cleanup` it registers runs when it returns. Called with no such scope
/// (outside any view or handler, or in a handler registered outside any scope), `done`'s
/// lasting things get scopes of their own, as at that top level.
///
/// When that scope ends first, `done` never runs: the result is dropped on the pool thread if
/// the scope ended before `work` returned, or at the next delivery, on the UI thread, if it
/// ended after (a value that wipes itself in its `Drop` is wiped either way). The result is
/// moved, never copied or logged.
///
/// At most [`SPAWN_THREADS`] jobs run at once and [`SPAWN_QUEUE_CAPACITY`] wait. Jobs start in
/// the order they were queued, but two may run at once, so no order is promised between their
/// results or their `done` calls. The pool's threads are made on demand, end after 30 s idle,
/// and end with the app.
///
/// A panic in `work` is caught on the pool thread, which lives on, and is re-raised on the UI
/// thread by the delivery that would have run `done`, after that delivery's other callbacks
/// and its effects ran; `done` does not run. It is re-raised only when its result is delivered
/// and its panic is the delivery's first: it is dropped with the result, not re-raised, when
/// the scope that owns `done` ended before its value ran, when the app is being dropped, or
/// when the app's inbox is full ([`MAX_INBOX_VALUES`] values) at the moment `work` ends (the
/// results of `spawn` count toward that bound, one per result queued since the last delivery); of
/// several panics in one delivery only the first is re-raised, and the others' payloads are
/// dropped. An abort ends the process.
///
/// If the inbox is full when `work` ends, `done` never runs, and its receiver stays registered
/// until the scope that owns it ends: for a `spawn` called with no owning scope, until the app
/// is dropped.
///
/// For results that must arrive in order, or for repeated or long-lived work (a session),
/// make one worker thread and give it a [`ui_channel`] sender.
///
/// ```
/// use framebind_core::{Signal, spawn};
///
/// /// Counts the words of a long text without holding up a frame. Call it from a handler.
/// fn count_words(text: String, words: Signal<Option<usize>>) {
///     let queued = spawn(
///         move || text.split_whitespace().count(),
///         move |count| words.set(Some(count)),
///     );
///     if !queued {
///         // Every thread is busy and the queue is full: nothing will come.
///         words.set(None);
///     }
/// }
/// ```
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn spawn<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) -> bool {
    if owner_disposed() {
        return false;
    }
    let owner = lasting_owner();
    // `done` runs as a call of the caller's lasting owner, as a handler's call does: what it
    // makes to last (a `spawn`, an `after` timer, a channel) belongs to that owner and
    // outlives `done`; what it makes for itself ends with it.
    let done_calls = CallScopes::under(owner);
    let scope = scope_below(owner);
    let tx = scope.run(|| ui_channel(run_done_once(scope, done_calls, done)));
    let job = Box::new(move || {
        let result = catch_unwind(AssertUnwindSafe(work));
        // Handed back (the scope ended, the inbox is full or closed): it drops here, on the
        // pool thread.
        drop(tx.send(result));
    });
    match ui_inbox().pool().push(job) {
        Ok(()) => true,
        Err(job) => {
            scope.dispose();
            drop(job);
            false
        }
    }
}

/// The receiver of one `spawn`: runs `done` with a result, in a call of the caller's lasting
/// owner, or re-raises `work`'s panic, then ends the receiver's scope.
fn run_done_once<T: 'static>(
    scope: Scope,
    mut done_calls: CallScopes,
    done: impl FnOnce(T) + 'static,
) -> impl FnMut(Result<T, Box<dyn Any + Send>>) + 'static {
    let mut done = Some(done);
    move |result| {
        let _end = DisposeOnDrop(scope);
        match result {
            Ok(value) => {
                if let Some(done) = done.take() {
                    // `None` (not run) once that owner is gone; its end ended this receiver
                    // too, so this is not reached.
                    done_calls.run(|| done(value));
                }
            }
            Err(panic) => resume_unwind(panic),
        }
    }
}
