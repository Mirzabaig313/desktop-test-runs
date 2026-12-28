//! The last call before a desktop window closes ([`on_window_close`]), and the bounded wait for the
//! work that it starts.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::App;
use crate::reactive::{Scope, extension, lasting_owner, on_cleanup, owner_disposed};
use crate::unwind::keep_first_panic;

#[cfg(test)]
mod tests;

/// The longest that a closing window waits for all [`CloseHold`]s together, in milliseconds. Then
/// it closes, whatever still runs.
pub const MAX_CLOSE_WAIT_MS: u32 = 2_000;

/// How often the wait runs the results of [`spawn`](crate::spawn) and the plugins' answers.
const DELIVERY_PERIOD: Duration = Duration::from_millis(5);

/// Runs `handler` once when the app's window is about to close, on Mac, Linux and Windows: the user
/// closes it or quits the app, or signs out. It is the last chance to save.
///
/// The program ends soon after, and cuts off what still runs on other threads. The [`CloseHold`]
/// that `handler` gets keeps the program alive while it exists. Move it into the work, or keep it
/// until the last answer has come. All holds together are waited for up to
/// [`MAX_CLOSE_WAIT_MS`], so an app cannot keep its window open.
///
/// ```
/// use framebind_core::{EditBuffer, Signal, on_window_close, spawn};
///
/// # fn write_file(_: &str) {}
/// /// Call it where the editor's view is built.
/// fn save_at_close(text: Signal<EditBuffer>) {
///     on_window_close(move |hold| {
///         let text = text.with(|text| text.text().to_owned());
///         spawn(
///             move || {
///                 write_file(&text);
///                 drop(hold);
///             },
///             |()| {},
///         );
///     });
/// }
/// ```
///
/// - **Before it** [`Env::foreground`](crate::Env::foreground) turns false, and what follows that
///   has run.
/// - **It runs on the UI thread, which the window waits for without a limit.** Do not write a file
///   or call a [`BlockingChannel`](crate::plugin::BlockingChannel) in it: that belongs into
///   [`spawn`](crate::spawn).
/// - **While the window waits,** plugins still answer, and the callbacks of `spawn`, of a
///   [`ui_channel`](crate::ui_channel) and of plugin calls run. Timers and frames do not.
/// - **It belongs to the current scope,** and is dropped with it. Several run in the order in which
///   they were registered. One that is registered after the close began does not run.
/// - **On a phone it never runs.** Android and iOS end an app in the background without a word, so
///   save when `Env::foreground` turns false. That is right on a desktop too, where this only adds
///   the wait.
/// - **A program that crashes, is killed or loses power** gets no call. Save while the user works,
///   and use this for the rest.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn on_window_close(handler: impl FnOnce(CloseHold) + 'static) {
    let handlers = extension::<CloseHandlers>();
    if handlers.is_closing.get() || owner_disposed() {
        return;
    }
    let id = handlers.next_id.get();
    handlers.next_id.set(id + 1);
    let owner = lasting_owner();
    handlers.waiting.borrow_mut().push_back(CloseHandler {
        id,
        owner,
        run: Box::new(handler),
    });
    if let Some(owner) = owner {
        owner.run(|| {
            on_cleanup(move || {
                let removed = extension::<CloseHandlers>().remove(id);
                // The handler's own `Drop` runs here, with nothing borrowed.
                drop(removed);
            });
        });
    }
}

/// Lets a closing window wait for work that [`on_window_close`] started, until it drops or
/// [`MAX_CLOSE_WAIT_MS`] have passed. It can drop on any thread.
#[must_use = "the window waits only while this exists"]
pub struct CloseHold {
    holds: Arc<Holds>,
}

impl CloseHold {
    fn new(holds: &Arc<Holds>) -> CloseHold {
        *holds.lock() += 1;
        CloseHold {
            holds: Arc::clone(holds),
        }
    }
}

impl Drop for CloseHold {
    fn drop(&mut self) {
        *self.holds.lock() -= 1;
        self.holds.changed.notify_all();
    }
}

impl fmt::Debug for CloseHold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloseHold").finish_non_exhaustive()
    }
}

/// How many [`CloseHold`]s there are.
#[derive(Default)]
struct Holds {
    count: Mutex<usize>,
    changed: Condvar,
}

impl Holds {
    fn lock(&self) -> MutexGuard<'_, usize> {
        self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits up to `bound` for the last hold to drop. Returns whether one is left.
    fn wait(&self, bound: Duration) -> bool {
        let (count, _) = self
            .changed
            .wait_timeout_while(self.lock(), bound, |count| *count > 0)
            .unwrap_or_else(PoisonError::into_inner);
        *count > 0
    }
}

struct CloseHandler {
    id: u64,
    owner: Option<Scope>,
    run: Box<dyn FnOnce(CloseHold)>,
}

/// The runtime's handlers.
#[derive(Default)]
struct CloseHandlers {
    waiting: RefCell<VecDeque<CloseHandler>>,
    next_id: Cell<u64>,
    is_closing: Cell<bool>,
}

impl CloseHandlers {
    fn remove(&self, id: u64) -> Option<CloseHandler> {
        let mut waiting = self.waiting.borrow_mut();
        let at = waiting.iter().position(|handler| handler.id == id)?;
        waiting.remove(at)
    }

    /// The next handler, taken out one by one: one that runs can end the scope of a later one.
    fn next(&self) -> Option<CloseHandler> {
        self.waiting.borrow_mut().pop_front()
    }
}

impl App {
    /// Runs the [`on_window_close`] handlers, then waits up to [`MAX_CLOSE_WAIT_MS`] for their
    /// [`CloseHold`]s. A second call does nothing.
    ///
    /// A desktop host calls it once, after [`App::set_foreground`] with false and before it closes
    /// the plugins.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    ///
    /// # Panics
    ///
    /// Raises the first panic of a handler or of a callback again, once the wait is over.
    pub fn window_closes(&mut self) {
        self.window_closes_within(Duration::from_millis(u64::from(MAX_CLOSE_WAIT_MS)));
    }

    fn window_closes_within(&mut self, bound: Duration) {
        let handlers = self.update(extension::<CloseHandlers>);
        if handlers.is_closing.replace(true) {
            return;
        }
        let holds = Arc::new(Holds::default());
        let start = Instant::now();
        let mut first = None;
        while let Some(handler) = handlers.next() {
            let hold = CloseHold::new(&holds);
            let ran = catch_unwind(AssertUnwindSafe(|| {
                self.update(|| match handler.owner {
                    Some(owner) => owner.run(|| (handler.run)(hold)),
                    None => (handler.run)(hold),
                });
            }));
            if let Err(panic) = ran {
                keep_first_panic(&mut first, panic);
            }
        }
        while holds.wait(DELIVERY_PERIOD.min(bound.saturating_sub(start.elapsed())))
            && start.elapsed() < bound
        {
            let delivered = catch_unwind(AssertUnwindSafe(|| self.deliver_plugin()));
            if let Err(panic) = delivered {
                keep_first_panic(&mut first, panic);
            }
        }
        if let Some(panic) = first {
            resume_unwind(panic);
        }
    }
}
