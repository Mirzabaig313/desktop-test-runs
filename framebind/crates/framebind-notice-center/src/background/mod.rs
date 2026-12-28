//! The time that an iPhone gives an app once it has left the screen: one background task for the
//! whole app, held while a call of any plugin runs and while a removal is still to be made again.
//!
//! An app that locks as it leaves the screen is suspended within the second. A suspended app makes
//! no second removal, and what its first one overtook then shows for as long as the app sleeps. The
//! system holds the app awake for as long as it has a background task, about 30 seconds at most.
//!
//! **When it ends.** A slot that a removal left unproved keeps the task until the next removal of
//! that slot, or until a newer show took its place. Otherwise the task ends [`LINGER_MS`] after the
//! last call: a half removes what is scheduled and what is on screen in two calls, and has a
//! clear wait behind a post that waits. An app without a task can be suspended between them. When
//! the system takes the time back, the task ends in that very call, since an app that keeps one is
//! killed.
//!
//! **After that no task begins for [`REST_MS`].** The system gives one that begins then, never says
//! that its time is over, and kills the app some 5 seconds after it took the first one back (seen
//! in the iOS 26.5 simulator, `0x2182BAD2`). A call in that time runs all the same, and the app is
//! suspended when the system likes. A removal that is still owed is made when the app runs again.
//! Once the app comes back to the front that is over.
//!
//! **No task is held with less than [`REST_MS`] of the app's time left.** The system tells the app on
//! its main thread that the time is over, and kills it 5 seconds later when a task is held still. On
//! a busy device the main thread gets no turn in them, and the app is killed over a task that would
//! have ended (seen in the iOS 27.2 simulator). So nobody waits for that word: while a task is held
//! the system is asked every [`CHECK_MS`] how much time is left. That covers a task of the app's own
//! too, which can have used the time up unheard. A new task is asked about after it began and not
//! before, since the system counts from then.
//!
//! Where the center gives no such time (every system but the iPhone, and an app extension) nothing
//! here waits for anything.

#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::names::Names;
use crate::notices::{Center, Kind, Scope};

/// How long the task outlives the last call, in milliseconds. A half waits for up to
/// [`SECOND_REMOVAL_MS`](crate::SECOND_REMOVAL_MS) between two calls that belong together, with a
/// clear maybe behind them.
pub(crate) const LINGER_MS: u32 = 1_250;

/// How long after the system took the time back no new task is asked for, in milliseconds.
pub(crate) const REST_MS: u32 = 10_000;

/// How often the time that is left is looked at while a task is held, in milliseconds.
pub(crate) const CHECK_MS: u32 = 2_000;

/// The end of a background task, to be called once, on any thread.
pub(crate) type EndTask = Box<dyn FnOnce() + Send>;

/// The one background task of the app, and what holds it.
#[derive(Default)]
pub(crate) struct Background {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The calls that run.
    running: usize,
    /// The slots of each plugin whose removal is to be made again.
    unproved: Vec<(Names, usize, Kind)>,
    /// When the last call ended.
    idle_since: Option<Instant>,
    /// When the system last took the app's time back.
    expired_at: Option<Instant>,
    task: Task,
    /// The number of the newest task.
    last: u64,
    /// A look at whether the task can end is on its way.
    has_look: bool,
    /// A look at the time that is left is on its way.
    has_check: bool,
}

#[derive(Default)]
enum Task {
    #[default]
    None,
    /// The system is being asked for the one with this number.
    Asked(u64),
    Held(u64, EndTask),
}

/// How a call left its slots.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Left {
    /// Nothing of them is to be removed again.
    Nothing,
    /// They are as they were.
    AsBefore,
    /// Their removal is to be made again.
    Unproved,
}

impl State {
    /// Whether the system took the time back too short a while ago to ask for more at `now`.
    fn rests(&self, now: Instant) -> bool {
        let rest = Duration::from_millis(REST_MS.into());
        self.expired_at
            .is_some_and(|at| now.saturating_duration_since(at) < rest)
    }

    /// Takes the task out when nothing holds it at `now`, or says how long to wait before the next
    /// look; `Err(None)` when a call or a removal holds it, whose end looks again.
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

    /// No code of anyone else's runs under the lock, so a poisoned one is whole.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a background task may begin at `now`.
    pub(crate) fn may_hold(&self, now: Instant) -> bool {
        !self.lock().rests(now)
    }

    /// The system took the time of a task back at `now`, one of someone else's in this app say.
    pub(crate) fn rest_from(&self, now: Instant) {
        self.lock().expired_at = Some(now);
    }

    /// The app comes back to the front, so nothing is left of the last expiry.
    pub(crate) fn came_to_front(&self) {
        self.lock().expired_at = None;
    }

    /// The system takes the time of the task `number` back, at `now`.
    fn expire(&self, number: u64, now: Instant) {
        let mut state = self.lock();
        state.expired_at = Some(now);
        let task = std::mem::take(&mut state.task);
        match task {
            Task::Held(held, end) if held == number => {
                // Nothing holds the next task but what comes after it began.
                state.unproved.clear();
                drop(state);
                end();
            }
            // One that `begin` has not got yet is ended there.
            Task::Asked(asked) if asked == number => {}
            task => state.task = task,
        }
    }

    /// Whether the app has too little time left to hold a task; no system but the iPhone counts it.
    fn is_almost_over(center: &Arc<dyn Center>) -> bool {
        let left = center.background_time_left_ms();
        left.is_some_and(|left| left < REST_MS)
    }

    /// Lets the task go when the app has little time left, and else looks again after a while, for
    /// as long as there is one.
    fn check(&self, center: &Arc<dyn Center>) {
        if center.background_time_left_ms().is_none() {
            return;
        }
        let is_over = Background::is_almost_over(center);
        let mut state = self.lock();
        match std::mem::take(&mut state.task) {
            Task::Held(_, end) if is_over => {
                // As after an expiry: what is owed is made without a task, or by the next run.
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

    /// Ends the task when nothing holds it, or looks again after a while.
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

/// A call that runs. When it drops it leaves its slots as it says, or unproved when it says
/// nothing: a removal that nobody finished proves nothing.
pub(crate) struct Hold<'a> {
    center: &'a Arc<dyn Center>,
    names: Names,
    slots: &'a [usize],
    scope: Scope,
    left: Left,
}

impl<'a> Hold<'a> {
    /// Has the app stay awake for a call about what `scope` has of `slots`, from now until the hold
    /// drops.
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
    /// Asks the system for the task `number`, with no lock held.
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
            // Its time was over before it was here.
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
