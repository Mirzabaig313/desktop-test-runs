//! The UI channel's inbox: the state that senders on any thread share behind one lock, and the UI
//! thread's side with the receivers.
//!
//! No user code runs or drops under the lock, and the host's wake hook is called outside it.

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

/// How many values may wait in one app's inbox between two deliveries, for all its receivers
/// together and with [`spawn`](super::spawn) results included. A send past it gets
/// [`UiSendError::Full`] with its value back.
pub const MAX_INBOX_VALUES: usize = 4_096;

/// The host's hook that arranges a delivery on the UI thread (see `App::set_wake`).
pub(crate) type WakeHook = Arc<dyn Fn() + Send + Sync>;

/// Holds a sender inside `push`, between the checks and the push.
#[cfg(test)]
type Park = Box<dyn Fn() + Send + Sync>;

pub(crate) type Value = Box<dyn Any + Send>;

/// The waiting values, oldest first, with their receivers' ids.
type Queue = VecDeque<(u64, Value)>;

/// The call scopes of a receiver's runs, and its `on_value`.
type Receiver = Rc<RefCell<(CallScopes, Box<dyn FnMut(Value)>)>>;

/// What the senders share with the UI thread. Senders hold it through a `Weak`.
#[derive(Default)]
pub(crate) struct InboxShared {
    state: Mutex<InboxState>,
    #[cfg(test)]
    park: Mutex<Option<Park>>,
}

#[derive(Default)]
struct InboxState {
    closed: bool,
    queue: Queue,
    /// The open receivers by id, with the number of values queued for each.
    open: FxHashMap<u64, usize>,
    /// Whether a wake was asked for since the last delivery.
    wake_asked: bool,
    wake: Option<WakeHook>,
}

impl InboxState {
    /// Returns the hook to call when this is the first ask since the last delivery. With no hook
    /// set it marks nothing, since `set_wake` asks for what waits by then.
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

    /// Queues `value` for receiver `id`, or hands it back. The checks and the push are one step
    /// under the lock. A value refused as `Full` asks for a wake too, since a delivery makes room.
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

    /// Calls the host's hook with no lock held. After a panic the next send asks again.
    fn call_wake(&self, wake: &WakeHook) {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| wake())) {
            self.lock().wake_asked = false;
            resume_unwind(panic);
        }
    }

    /// Asks for a wake on behalf of the image cache, whose results share this inbox's delivery. The
    /// caller must have queued its result before. The delivery resets the wake before it takes
    /// those results, so none waits without one.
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

    /// Whether receiver `id` still takes values.
    pub(crate) fn is_open(&self, id: u64) -> bool {
        let state = self.lock();
        !state.closed && state.open.contains_key(&id)
    }
}

#[cfg(test)]
impl InboxShared {
    /// Makes every later push call `park` after its checks, with the lock held.
    pub(crate) fn park_before_push(&self, park: Park) {
        *self.park.lock().unwrap_or_else(PoisonError::into_inner) = Some(park);
    }

    /// Whether some thread holds the lock.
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

/// The UI thread's side of the UI channel, one per runtime.
pub(crate) struct UiInbox {
    pub(crate) shared: Arc<InboxShared>,
    receivers: RefCell<FxHashMap<u64, Receiver>>,
    /// Counts from 1 and never reuses an id.
    next_id: Cell<u64>,
    /// An empty queue to swap with the shared one at each delivery, for its room.
    spare: RefCell<Queue>,
    /// `spawn`'s pool, made at its first job.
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

/// The current runtime's inbox.
pub(crate) fn ui_inbox() -> Rc<UiInbox> {
    extension::<UiInbox>()
}

impl UiInbox {
    /// Registers a receiver whose runs get `scopes`, and returns its id. After [`UiInbox::close`]
    /// the id is never open.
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

    /// Closes receiver `id`. The values queued for it drop at the next delivery. Its `on_value`
    /// drops here, or when its current run ends.
    pub(crate) fn unregister(&self, id: u64) {
        self.shared.lock().open.remove(&id);
        let receiver = self.receivers.borrow_mut().remove(&id);
        drop(receiver);
    }

    /// Sets the host's wake hook, and calls it at once when values already wait. After
    /// [`UiInbox::close`] the hook is dropped.
    pub(crate) fn set_wake(&self, wake: WakeHook) {
        let (old, call) = {
            let mut state = self.shared.lock();
            if state.closed {
                (Some(wake), None)
            } else {
                // Restarted from what waits now: a picture that asked the old hook asks again when
                // the caller runs `wake_if_ready`.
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

    #[cfg(test)]
    pub(crate) fn receiver_count(&self) -> usize {
        self.receivers.borrow().len()
    }

    pub(crate) fn has_values(&self) -> bool {
        !self.shared.lock().queue.is_empty()
    }

    /// Runs every value queued now, in order, each in a fresh call scope below its receiver's. A
    /// value sent meanwhile waits for the next delivery. The first panic is returned once all ran.
    pub(crate) fn deliver(&self) -> Delivered {
        let mut done = Delivered {
            ran: false,
            panic: None,
        };
        let mut values = self.spare.take();
        {
            let mut state = self.shared.lock();
            // A send after this point asks for a wake again. One before it is in this swap.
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

    /// Runs one value in its receiver, or drops it when the receiver is gone. Dropping the receiver
    /// may run cleanups, so it has a `catch_unwind` of its own.
    fn run(&self, id: u64, value: Value, done: &mut Delivered) {
        let receiver = self.receivers.borrow().get(&id).cloned();
        let mut called = false;
        let ran = catch_unwind(AssertUnwindSafe(|| {
            let Some(receiver) = &receiver else { return };
            // Never already borrowed: a delivery is not re-entrant, since `on_value` cannot reach
            // the app.
            let mut runs = receiver.borrow_mut();
            let (scopes, on_value) = &mut *runs;
            // Calls nothing once the receiver's scope is gone, and the value drops.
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

    /// Refuses every later send, drops the queued values and the wake hook with no lock held, then
    /// closes `spawn`'s pool.
    ///
    /// # Panics
    ///
    /// Raises the first panic of a value's, the hook's or a job's `Drop` again, after all of them
    /// have dropped. While the thread already unwinds, it is dropped instead.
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
            // Raising a second panic while unwinding would abort the process.
            if std::thread::panicking() {
                drop_panic_payload(panic);
            } else {
                resume_unwind(panic);
            }
        }
    }

    /// `spawn`'s pool, made at its first job. Made after [`UiInbox::close`], it is closed too.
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
    /// Closes the inbox with its runtime, so a queued value never drops on a sender's thread that
    /// held the last `Arc`.
    fn drop(&mut self) {
        self.close();
    }
}
