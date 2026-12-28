//! A value from any thread, delivered to the UI thread.
//!
//! [`ui_channel`] registers a receiver and returns a [`UiSender`] for other threads. The next
//! [`App::deliver_plugin`](crate::App::deliver_plugin) or [`App::frame`](crate::App::frame) runs
//! the receiver's `on_value` with each value, after the plugin replies and events.
//!
//! A value is moved, never copied, formatted or logged. It is delivered, handed back in
//! [`UiSendError`], or dropped on the UI thread when its receiver has gone.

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

/// How many values may wait for one receiver between two deliveries. A send past it gets
/// [`UiSendError::Full`] with its value back. [`MAX_INBOX_VALUES`] bounds all receivers of an app
/// together.
///
/// Estimate: a worker reporting progress should not reach it within a frame.
pub const UI_CHANNEL_CAPACITY: usize = 256;

/// How many [`spawn`] jobs may run at once, each on its own thread.
///
/// Estimate: room for a short job beside a long one that still leaves cores for the UI and render
/// threads.
pub const SPAWN_THREADS: usize = 2;

/// How many [`spawn`] jobs may wait for a thread. A `spawn` past it returns false.
///
/// Estimate.
pub const SPAWN_QUEUE_CAPACITY: usize = 64;

/// The sending end of a [`ui_channel`], usable from any thread.
///
/// It may outlive its receiver's scope and the app. A send then hands the value back. `Debug` shows
/// only the receiver's id.
pub struct UiSender<T: Send + 'static> {
    inbox: Weak<InboxShared>,
    /// Counts from 1 and is never reused within an app. 0 for a sender that was closed from the
    /// start.
    id: u64,
    _value: PhantomData<fn(T)>,
}

impl<T: Send + 'static> UiSender<T> {
    /// Queues `value` for the receiver's `on_value`, from any thread. It runs on the UI thread at
    /// the next delivery, never inside this call. Values sent from one thread arrive in the order
    /// they were sent.
    ///
    /// The first send since the last delivery calls the host's wake hook
    /// ([`App::set_wake`](crate::App::set_wake)) on this thread, with no lock held, so an app at
    /// rest gets a delivery.
    ///
    /// # Errors
    ///
    /// Returns the value in [`UiSendError::Closed`] when the receiver's scope ended or the app was
    /// dropped, and in [`UiSendError::Full`] when [`UI_CHANNEL_CAPACITY`] values wait for this
    /// receiver or [`MAX_INBOX_VALUES`] wait in the app. A full queue is free again after the next
    /// delivery.
    ///
    /// # Panics
    ///
    /// When the host's wake hook panics. A value that was queued stays queued, and a refused one is
    /// dropped.
    pub fn send(&self, value: T) -> Result<(), UiSendError<T>> {
        let Some(inbox) = self.inbox.upgrade() else {
            return Err(UiSendError::Closed(value));
        };
        inbox.push(self.id, value)
    }

    /// Whether the receiver's scope ended or the app was dropped.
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

/// Why [`UiSender::send`] refused a value, with the value.
///
/// `Debug` and `Display` never show the value. [`UiSendError::into_inner`] takes it back whatever
/// the variant.
#[non_exhaustive]
pub enum UiSendError<T> {
    /// The receiver's scope ended, or the app was dropped.
    Closed(T),
    /// [`UI_CHANNEL_CAPACITY`] values wait for this receiver, or [`MAX_INBOX_VALUES`] for all
    /// receivers of the app. A send after the next delivery may succeed.
    Full(T),
}

impl<T> UiSendError<T> {
    /// The refused value, to wipe it or send it again.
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

/// Registers `on_value` as a receiver on the UI thread and returns the sender for other threads.
///
/// The receiver belongs to the current scope. Inside a handler or a ticker it belongs to the scope
/// that one was made in, so a channel made by one tap still delivers after the next. When that
/// scope ends, later sends return [`Closed`](UiSendError::Closed) and the values still queued are
/// dropped on the UI thread.
///
/// Signals, effects and scopes that a run of `on_value` makes live until the next run. An
/// [`after`](crate::after) timer, a channel or a plugin call made in a run lives as long as the
/// receiver, so channels made once per value pile up. Make channels while building the view, or
/// inside `create_scope(None).run(..)` to end one with its run.
///
/// Called in a scope that was disposed, it drops `on_value` and returns a closed sender.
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
        // An id has one type, so this always matches.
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

/// Ends the receiver of a `spawn` after its one run, also when that panics.
struct DisposeOnDrop(Scope);

impl Drop for DisposeOnDrop {
    fn drop(&mut self) {
        self.0.dispose();
    }
}

/// Runs `work` on a pool thread, then `done` with its result on the UI thread at the next delivery
/// ([`App::deliver_plugin`](crate::App::deliver_plugin) or [`App::frame`](crate::App::frame)).
///
/// Returns false, with `work` and `done` dropped, when [`SPAWN_QUEUE_CAPACITY`] jobs already wait,
/// when no thread can be started, when the current scope was disposed, or while the app is being
/// dropped.
///
/// `done` belongs to the current scope, or inside a handler to the scope the handler was made in.
/// If that scope ends first, `done` never runs and the result is dropped. Signals and effects that
/// `done` makes end with it. A timer, a channel or another `spawn` made in it belongs to the scope.
///
/// At most [`SPAWN_THREADS`] jobs run at once. They start in the order they were queued but may
/// finish in any order. For ordered results or long-lived work, give a thread of your own a
/// [`ui_channel`] sender. The pool's threads start on demand and end after 30 s without work.
///
/// A panic in `work` is raised again on the UI thread by the delivery that would have run `done`,
/// unless another panic came first there.
///
/// If the app's inbox is full ([`MAX_INBOX_VALUES`]) when `work` ends, the result is dropped, a
/// panic included, and `done` never runs.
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
    // `done` runs as a call of the caller's lasting owner, so a timer or a channel it makes
    // outlives it.
    let done_calls = CallScopes::under(owner);
    let scope = scope_below(owner);
    let tx = scope.run(|| ui_channel(run_done_once(scope, done_calls, done)));
    let job = Box::new(move || {
        let result = catch_unwind(AssertUnwindSafe(work));
        // A value handed back drops here, on the pool thread.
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

/// The receiver of one `spawn`: runs `done` with the result or raises `work`'s panic again, then
/// ends the receiver's scope.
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
                    // The end of the owner also ended this receiver, so this always runs `done`.
                    done_calls.run(|| done(value));
                }
            }
            Err(panic) => resume_unwind(panic),
        }
    }
}
