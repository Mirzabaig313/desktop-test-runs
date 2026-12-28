//! The one background task that keeps an iPhone app awake after it left the screen, held while any
//! plugin's call runs and while a removal is still to be repeated. A suspended app would make no
//! second removal, and a notification that overtook the first one would stay on screen.
//!
//! The task ends [`LINGER_MS`] after the last call, since a half's removal takes several calls and
//! an app without a task can be suspended between them. When the system takes the time back, the
//! task ends within that call, or the app is killed.
//!
//! After that no task begins for [`REST_MS`], unless the app comes to the front. The system would
//! grant one, never report its end, and kill the app about 5 seconds after the expiry (iOS 26.5
//! simulator, `0x2182BAD2`). Calls run without a task in that time.
//!
//! The system reports the expiry on the main thread and kills the app 5 seconds later if a task is
//! still held. A busy main thread can miss that, so the time left is also polled every
//! [`CHECK_MS`], and a task is let go when less than [`REST_MS`] remains. It is asked after a task
//! began, since the system counts from then.
//!
//! Systems other than the iPhone, and app extensions, give no such time, and nothing here waits
//! there.

#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::names::Names;
use crate::notices::{Center, Kind, Scope};

/// How long the task outlives the last call, in milliseconds. A half waits up to
/// [`SECOND_REMOVAL_MS`](crate::SECOND_REMOVAL_MS) between two calls that belong together.
pub(crate) const LINGER_MS: u32 = 1_250;

/// How long after an expiry no new task is asked for, and the least time left at which one is held,
/// in milliseconds.
pub(crate) const REST_MS: u32 = 10_000;

/// How often the time left is polled while a task is held, in milliseconds.
pub(crate) const CHECK_MS: u32 = 2_000;

pub(crate) type EndTask = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub(crate) struct Background {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    running: usize,
    /// The slots whose removal is to be repeated.
    unproved: Vec<(Names, usize, Kind)>,
    idle_since: Option<Instant>,
    /// When the system last took the time back.
    expired_at: Option<Instant>,
    task: Task,
    last: u64,
    /// A call of [`Background::look`] is scheduled.
    has_look: bool,
    /// A call of [`Background::check`] is scheduled.
    has_check: bool,
}

#[derive(Default)]
enum Task {
    #[default]
    None,
    Asked(u64),
    Held(u64, EndTask),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Left {
    /// Nothing is to be removed again.
    Nothing,
    AsBefore,
    Unproved,
}

impl State {
    fn rests(&self, now: Instant) -> bool {
        let rest = Duration::from_millis(REST_MS.into());
        self.expired_at
            .is_some_and(|at| now.saturating_duration_since(at) < rest)
    }

    /// Takes the task if nothing holds it. Otherwise returns how long to wait before looking again,
    /// or `None` if the end of a call will look again.
    fn take_idle(&mut self, now: Instant) -> Result<EndTask, Option<Duration>> {
        if self.running > 0 || !self.unproved.is_empty() {
            return Err(None);
        }
        let linger = Duration::from_millis(LINGER_MS.into());
        let idle = self
            .idle_since
            .map_or(linger, |since| now.saturating_duration_since(since));
        match std::mem::take(&mut self.task) {
            Task::Held(_, end) if idle >= linger => Ok(end),
            Task::None => Err(None),
            task => {
                self.task = task;
                Err(Some(linger.saturating_sub(idle)))
            }
        }
    }
}

impl Background {
    pub(crate) const fn new() -> Background {
        Background {
            state: Mutex::new(State {
                running: 0,
                unproved: Vec::new(),
                idle_since: None,
                expired_at: None,
                task: Task::None,
                last: 0,
                has_look: false,
                has_check: false,
            }),
        }
    }

    /// A poisoned lock is safe to use: no foreign code runs under it.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn may_hold(&self, now: Instant) -> bool {
        !self.lock().rests(now)
    }

    /// The system took back the time of a task, maybe another one of this app's.
    pub(crate) fn rest_from(&self, now: Instant) {
        self.lock().expired_at = Some(now);
    }

    /// The app is in front again, which ends the rest after an expiry.
    pub(crate) fn came_to_front(&self) {
        self.lock().expired_at = None;
    }

    fn expire(&self, number: u64, now: Instant) {
        let mut state = self.lock();
        state.expired_at = Some(now);
        let task = std::mem::take(&mut state.task);
        match task {
            Task::Held(held, end) if held == number => {
                // The next task is held only by what comes after it began.
                state.unproved.clear();
                drop(state);
                end();
            }
            // Not stored yet. [`Background::ask`] ends it.
            Task::Asked(asked) if asked == number => {}
            task => state.task = task,
        }
    }

    fn is_almost_over(center: &Arc<dyn Center>) -> bool {
        let left = center.background_time_left_ms();
        left.is_some_and(|left| left < REST_MS)
    }

    /// Lets the task go if the app has little time left. Otherwise checks again later, as long as
    /// there is a task.
    fn check(&self, center: &Arc<dyn Center>) {
        if center.background_time_left_ms().is_none() {
            return;
        }
        let is_over = Background::is_almost_over(center);
        let mut state = self.lock();
        match std::mem::take(&mut state.task) {
            Task::Held(_, end) if is_over => {
                // As after an expiry: a removal still owed is made without a task, or by the next
                // run.
                state.unproved.clear();
                drop(state);
                end();
            }
            Task::None => {}
            task => {
                state.task = task;
                if std::mem::replace(&mut state.has_check, true) {
                    return;
                }
                drop(state);
                let for_check = Arc::clone(center);
                let again = move || {
                    let background = for_check.owners().background();
                    background.lock().has_check = false;
                    background.check(&for_check);
                };
                center.after(CHECK_MS, Box::new(again));
            }
        }
    }

    fn look(&self, center: &Arc<dyn Center>) {
        let now = center.now();
        let mut state = self.lock();
        match state.take_idle(now) {
            Ok(end) => {
                drop(state);
                end();
            }
            Err(Some(left)) if !state.has_look => {
                state.has_look = true;
                drop(state);
                let left = u32::try_from(left.as_millis()).unwrap_or(LINGER_MS);
                let for_look = Arc::clone(center);
                center.after(
                    left.max(1),
                    Box::new(move || {
                        let background = for_look.owners().background();
                        background.lock().has_look = false;
                        background.look(&for_look);
                    }),
                );
            }
            Err(_) => {}
        }
    }
}

/// A running call. Its drop marks the slots as `left` says. They count as unproved by default,
/// since a removal that nobody finished proves nothing.
pub(crate) struct Hold<'a> {
    center: &'a Arc<dyn Center>,
    names: Names,
    slots: &'a [usize],
    scope: Scope,
    left: Left,
}

impl<'a> Hold<'a> {
    pub(crate) fn begin(
        center: &'a Arc<dyn Center>,
        names: Names,
        slots: &'a [usize],
        scope: Scope,
    ) -> Hold<'a> {
        let background = center.owners().background();
        let now = center.now();
        let mut state = background.lock();
        state.running += 1;
        if matches!(state.task, Task::None) && !state.rests(now) {
            state.last += 1;
            let number = state.last;
            state.task = Task::Asked(number);
            drop(state);
            background.ask(center, number);
        }
        Hold {
            center,
            names,
            slots,
            scope,
            left: Left::Unproved,
        }
    }

    pub(crate) fn leaves(&mut self, left: Left) {
        self.left = left;
    }
}

impl Background {
    /// Asks the system for the task `number`, without the lock.
    fn ask(&self, center: &Arc<dyn Center>, number: u64) {
        let for_expiry = Arc::clone(center);
        let expired = Box::new(move || {
            let now = for_expiry.now();
            for_expiry.owners().background().expire(number, now);
        });
        let end = center.begin_background_task(expired);
        let end = match end {
            Some(end) if Background::is_almost_over(center) => {
                end();
                None
            }
            end => end,
        };
        let mut state = self.lock();
        let is_awaited = matches!(state.task, Task::Asked(asked) if asked == number);
        match end {
            Some(end) if is_awaited => {
                state.task = Task::Held(number, end);
                drop(state);
                self.check(center);
            }
            // It expired before it could be stored.
            Some(end) => {
                drop(state);
                end();
            }
            None if is_awaited => {
                state.task = Task::None;
                state.unproved.clear();
            }
            None => {}
        }
    }
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        let background = self.center.owners().background();
        let now = self.center.now();
        let kind = match self.scope {
            Scope::Both | Scope::Shown => Kind::Shown,
            Scope::Scheduled => Kind::Scheduled,
        };
        let mut state = background.lock();
        state.running -= 1;
        state.idle_since = Some(now);
        if self.left != Left::AsBefore {
            state.unproved.retain(|(names, slot, of)| {
                *names != self.names || !self.slots.contains(slot) || *of != kind
            });
        }
        if self.left == Left::Unproved && !matches!(state.task, Task::None) {
            let ours = self.slots.iter().map(|slot| (self.names, *slot, kind));
            state.unproved.extend(ours);
        }
        drop(state);
        background.look(self.center);
    }
}
