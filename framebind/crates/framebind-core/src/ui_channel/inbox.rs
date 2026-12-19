//! The UI channel's inbox: the state senders on any thread share behind one lock, and the UI
//! thread's side, which keeps the receivers and runs the values.
//!
//! No user code runs under the lock: a value is boxed and queued there, and taken out in one
//! swap; every run, and every drop of a value or a receiver, happens outside it, on the UI
//! thread. The host's wake hook is called outside it too, on the sender's thread.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_text::hash::FxHashMap;

use super::pool::SpawnPool;
use super::{UI_CHANNEL_CAPACITY, UiSendError};
use crate::plugin::Delivered;
use crate::reactive::{CallScopes, extension};
use crate::unwind::{drop_panic_payload, keep_first_panic};

/// How many values may wait in one app's inbox in all, between two deliveries, for all its
/// receivers together, [`spawn`](super::spawn) results included: sixteen receivers at
/// [`UI_CHANNEL_CAPACITY`]. A send past it gets [`UiSendError::Full`] with its value back,
/// until the next delivery takes the queue. A bound on the UI thread's memory whatever the
/// number of receivers.
pub const MAX_INBOX_VALUES: usize = 4_096;

/// The host's wake hook (see `App::set_wake`): it arranges a delivery on the UI thread.
pub(crate) type WakeHook = Arc<dyn Fn() + Send + Sync>;

/// A test's parking point inside `push`, between the checks and the push.
#[cfg(test)]
type Park = Box<dyn Fn() + Send + Sync>;

/// A value on its way to the UI thread, its type erased.
pub(crate) type Value = Box<dyn Any + Send>;

/// The values waiting, oldest first, each with its receiver's id.
type Queue = VecDeque<(u64, Value)>;

/// A receiver's runs: the call scopes they get (below the receiver's scope), and the erased
/// `on_value`.
type Receiver = Rc<RefCell<(CallScopes, Box<dyn FnMut(Value)>)>>;

/// What the senders share with the UI thread. Senders hold it through a `Weak` only.
#[derive(Default)]
pub(crate) struct InboxShared {
    state: Mutex<InboxState>,
    #[cfg(test)]
    park: Mutex<Option<Park>>,
}

#[derive(Default)]
struct InboxState {
    /// Set when the app is dropped: every send is refused from then on.
    closed: bool,
    queue: Queue,
    /// The open receivers by id, each with the number of values queued for it since the last
    /// delivery.
    open: FxHashMap<u64, usize>,
    /// A wake was asked for since the last delivery: later sends ask for none until the next.
    wake_asked: bool,
    /// The host's hook, if it set one.
    wake: Option<WakeHook>,
}

impl InboxState {
    /// Marks this delivery cycle's wake as asked for, and returns the hook to call when this is
    /// the cycle's first ask and a hook is set. With no hook set it marks nothing: the hook's
    /// `set_wake` finds what waits (values here, pictures in the image cache's queue) and asks
    /// then, so an ask made before the hook is never swallowed.
    fn ask_for_wake(&mut self) -> Option<WakeHook> {
        if self.wake_asked {
            return None;
        }
        let wake = self.wake.clone()?;
        self.wake_asked = true;
        Some(wake)
    }
}

impl InboxShared {
    /// A poisoned lock is taken over: no user code runs under it, so its state is whole.
    fn lock(&self) -> MutexGuard<'_, InboxState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Any thread: queues `value` for receiver `id`, or hands it back: `Closed` when the inbox
    /// is closed or the receiver is gone, `Full` when [`UI_CHANNEL_CAPACITY`] values wait for
    /// the receiver or [`MAX_INBOX_VALUES`] wait in all. The checks and the push sit under one
    /// lock, so a value is either queued (and then delivered, or dropped on the UI thread) or
    /// handed back.
    ///
    /// A queued value, and one refused as `Full` (a delivery makes room), asks for the
    /// delivery cycle's wake: the first ask since the last delivery calls the host's hook,
    /// after the lock is let go. A `Closed` one asks for nothing.
    pub(crate) fn push<T: Send + 'static>(&self, id: u64, value: T) -> Result<(), UiSendError<T>> {
        let (pushed, wake) = {
            let mut state = self.lock();
            let pushed = self.check_and_push(&mut state, id, value);
            let wants_wake = !matches!(pushed, Err(UiSendError::Closed(_)));
            (pushed, wants_wake.then(|| state.ask_for_wake()).flatten())
        };
        if let Some(wake) = wake {
            self.call_wake(&wake);
        }
        pushed
    }

    /// Under the lock: the closed check, the two bounds, then the push.
    fn check_and_push<T: Send + 'static>(
        &self,
        state: &mut InboxState,
        id: u64,
        value: T,
    ) -> Result<(), UiSendError<T>> {
        if state.closed {
            return Err(UiSendError::Closed(value));
        }
        let total = state.queue.len();
        let Some(queued) = state.open.get_mut(&id) else {
            return Err(UiSendError::Closed(value));
        };
        if *queued >= UI_CHANNEL_CAPACITY || total >= MAX_INBOX_VALUES {
            return Err(UiSendError::Full(value));
        }
        *queued += 1;
        #[cfg(test)]
        self.park_point();
        state.queue.push_back((id, Box::new(value)));
        Ok(())
    }

    /// Calls the host's hook with no lock held. A hook that panics leaves the inbox whole: the
    /// cycle's wake is marked not asked for, so the next send asks again, and the panic goes on
    /// to the caller (a value queued by the same send stays queued).
    fn call_wake(&self, wake: &WakeHook) {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| wake())) {
            self.lock().wake_asked = false;
            resume_unwind(panic);
        }
    }

    /// Any thread: asks for the delivery cycle's wake for a queue that shares this inbox's
    /// delivery (the image cache's results), as a queued value does: the first ask since the
    /// last delivery calls the host's hook, after the lock is let go. A closed inbox asks
    /// nothing. The caller has queued its item before it asks, and the delivery ends the cycle
    /// before it takes that queue, so no item waits without a wake.
    pub(crate) fn ask_wake(&self) {
        let wake = {
            let mut state = self.lock();
            if state.closed {
                return;
            }
            state.ask_for_wake()
        };
        if let Some(wake) = wake {
            self.call_wake(&wake);
        }
    }

    /// Any thread: whether receiver `id` still takes values.
    pub(crate) fn is_open(&self, id: u64) -> bool {
        let state = self.lock();
        !state.closed && state.open.contains_key(&id)
    }
}

#[cfg(test)]
impl InboxShared {
    /// Makes every later push call `park` after its checks and before its push, with the lock
    /// held, so a test can hold a sender there.
    pub(crate) fn park_before_push(&self, park: Park) {
        *self.park.lock().unwrap_or_else(PoisonError::into_inner) = Some(park);
    }

    /// Whether some thread holds the lock now.
    pub(crate) fn is_locked(&self) -> bool {
        matches!(
            self.state.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        )
    }

    fn park_point(&self) {
        if let Some(park) = &*self.park.lock().unwrap_or_else(PoisonError::into_inner) {
            park();
        }
    }
}

/// The UI thread's side of the UI channel, one per runtime (a runtime extension, as the
/// plugin side is).
pub(crate) struct UiInbox {
    pub(crate) shared: Arc<InboxShared>,
    receivers: RefCell<FxHashMap<u64, Receiver>>,
    /// The next receiver's id: from 1, never reused within a runtime.
    next_id: Cell<u64>,
    /// An empty queue to swap with the shared one at each delivery, so neither side grows a
    /// queue in steady use.
    spare: RefCell<Queue>,
    /// `spawn`'s pool, made at its first job: an app that never spawns has no pool thread.
    pool: OnceCell<SpawnPool>,
}

impl Default for UiInbox {
    fn default() -> UiInbox {
        UiInbox {
            shared: Arc::default(),
            receivers: RefCell::default(),
            next_id: Cell::new(1),
            spare: RefCell::default(),
            pool: OnceCell::new(),
        }
    }
}

/// UI thread, inside the runtime: the runtime's inbox.
pub(crate) fn ui_inbox() -> Rc<UiInbox> {
    extension::<UiInbox>()
}

impl UiInbox {
    /// UI thread: registers a receiver whose runs get `scopes`, and returns its id. After
    /// [`UiInbox::close`] the id is never open, so its sender is closed.
    pub(crate) fn register(&self, scopes: CallScopes, on_value: Box<dyn FnMut(Value)>) -> u64 {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        {
            let mut state = self.shared.lock();
            if !state.closed {
                state.open.insert(id, 0);
            }
        }
        let receiver = Rc::new(RefCell::new((scopes, on_value)));
        self.receivers.borrow_mut().insert(id, receiver);
        id
    }

    /// UI thread: receiver `id` takes no more values. Values already queued for it stay queued
    /// and drop at the next delivery (or with the app), on the UI thread. Its `on_value` drops
    /// here, with no borrow held, unless it is running now (then when its run ends).
    pub(crate) fn unregister(&self, id: u64) {
        self.shared.lock().open.remove(&id);
        let receiver = self.receivers.borrow_mut().remove(&id);
        drop(receiver);
    }

    /// UI thread: sets the host's wake hook, replacing any earlier one (dropped here, with no
    /// lock held). When values already wait, the cycle's wake is asked for and the new hook is
    /// called once, at once, outside the lock: a value sent before the hook (in the root's
    /// build) is not left waiting for a frame. After [`UiInbox::close`] the hook drops at once.
    pub(crate) fn set_wake(&self, wake: WakeHook) {
        let (old, call) = {
            let mut state = self.shared.lock();
            if state.closed {
                (Some(wake), None)
            } else {
                // The new hook was never asked, whatever the old one was: the flag restarts
                // from what waits now, so a result that asked the old hook (a picture) asks
                // this one when the caller runs `wake_if_ready` next.
                state.wake_asked = !state.queue.is_empty();
                let call = state.wake_asked.then(|| Arc::clone(&wake));
                (state.wake.replace(wake), call)
            }
        };
        drop(old);
        if let Some(call) = call {
            self.shared.call_wake(&call);
        }
    }

    /// How many receivers are registered.
    #[cfg(test)]
    pub(crate) fn receiver_count(&self) -> usize {
        self.receivers.borrow().len()
    }

    /// UI thread: whether a value waits for a delivery.
    pub(crate) fn has_values(&self) -> bool {
        !self.shared.lock().queue.is_empty()
    }

    /// UI thread, inside the runtime: runs every value queued now, in the order it was queued,
    /// each in a fresh call scope below its receiver's. A value sent meanwhile (by an
    /// `on_value` too) waits for the next delivery. A value whose receiver is gone drops here.
    /// A panicking `on_value` does not stop the rest; the first panic is handed back for the
    /// caller to re-raise.
    pub(crate) fn deliver(&self) -> Delivered {
        let mut done = Delivered {
            ran: false,
            panic: None,
        };
        let mut values = self.spare.take();
        {
            let mut state = self.shared.lock();
            // A send after this point asks for a wake again; one before it is in this swap.
            state.wake_asked = false;
            if !state.queue.is_empty() {
                std::mem::swap(&mut state.queue, &mut values);
                state.open.values_mut().for_each(|queued| *queued = 0);
            }
        }
        while let Some((id, value)) = values.pop_front() {
            self.run(id, value, &mut done);
        }
        *self.spare.borrow_mut() = values;
        done
    }

    /// Runs one value in its receiver, or drops it when the receiver is gone. Its drop is
    /// inside `catch_unwind` too, and so is the drop of the receiver's last reference (a
    /// `spawn`'s, which its run unregistered), with the cleanups of what its `done` made: in a
    /// second `catch_unwind`, after the first panic is kept.
    fn run(&self, id: u64, value: Value, done: &mut Delivered) {
        let receiver = self.receivers.borrow().get(&id).cloned();
        let mut called = false;
        let ran = catch_unwind(AssertUnwindSafe(|| {
            let Some(receiver) = &receiver else { return };
            // Never busy: a delivery is not re-entrant (only `App::deliver_plugin`, which takes
            // the app by `&mut`, runs one, and `on_value` cannot reach the app), and one run
            // ends before the next value. Were it busy, the panic would be re-raised, not
            // swallowed with the value.
            let mut runs = receiver.borrow_mut();
            let (scopes, on_value) = &mut *runs;
            // `None` once the receiver's scope is gone: then the value drops unrun.
            scopes.run(|| {
                called = true;
                on_value(value);
            });
        }));
        done.ran |= called;
        if let Err(panic) = ran {
            done.keep_panic(panic);
        }
        if let Err(panic) = catch_unwind(AssertUnwindSafe(move || drop(receiver))) {
            done.keep_panic(panic);
        }
    }

    /// UI thread: refuses every later send and drops the values still queued and the host's
    /// wake hook, here (the `App`'s drop), with no lock held, then closes `spawn`'s pool (its
    /// waiting jobs drop here, unrun). A send after it asks for no wake. Calling it again does
    /// nothing.
    ///
    /// # Panics
    ///
    /// When a value's `Drop` panics (a `spawn` result's panic payload included), or the hook's
    /// or a waiting job's: every other value still drops, the hook drops and the pool closes,
    /// then the first of these panics (the values', then the hook's, then the jobs') is
    /// re-raised; a later one's payload is dropped safely. While the thread already unwinds
    /// (the app dropped during a panic), none is re-raised: the panic in flight goes on, and
    /// the first one's payload is dropped safely too.
    pub(crate) fn close(&self) {
        let (values, wake) = {
            let mut state = self.shared.lock();
            state.closed = true;
            state.open.clear();
            (std::mem::take(&mut state.queue), state.wake.take())
        };
        let mut first = None;
        for (_, value) in values {
            if let Err(panic) = catch_unwind(AssertUnwindSafe(move || drop(value))) {
                keep_first_panic(&mut first, panic);
            }
        }
        let wake_dropped = catch_unwind(AssertUnwindSafe(move || drop(wake)));
        let pool_closed = catch_unwind(AssertUnwindSafe(|| {
            if let Some(pool) = self.pool.get() {
                pool.close();
            }
        }));
        for ended in [wake_dropped, pool_closed] {
            if let Err(panic) = ended {
                keep_first_panic(&mut first, panic);
            }
        }
        if let Some(panic) = first {
            // A panic that unwinds already (the app dropped during an unwind) is the first: a
            // second one raised out of this drop would abort the process.
            if std::thread::panicking() {
                drop_panic_payload(panic);
            } else {
                resume_unwind(panic);
            }
        }
    }

    /// UI thread: `spawn`'s pool, made now if this is its first job. Made after
    /// [`UiInbox::close`], it is closed at once, so it hands every job back.
    pub(crate) fn pool(&self) -> &SpawnPool {
        self.pool.get_or_init(|| {
            let pool = SpawnPool::new();
            if self.shared.lock().closed {
                pool.close();
            }
            pool
        })
    }
}

impl Drop for UiInbox {
    /// Closes the inbox when its runtime drops it, so a value still queued (a runtime with no
    /// `App`) drops on the UI thread, never on a sender's thread that held the last `Arc`.
    fn drop(&mut self) {
        self.close();
    }
}
