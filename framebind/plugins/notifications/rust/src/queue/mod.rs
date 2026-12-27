//! The calls that change what is on screen, in their order: one show on its way and at most
//! `MAX_WAITING_SHOWS` that wait, a newer one of an id in the place of the older.
//!
//! The platform half answers a show `MIN_SHOW_INTERVAL_MS` after it posts, so the answer is the
//! interval: the next show goes out when it arrives. No timer is involved, so the pace holds while
//! the app draws no frame.
//!
//! A `clear` is a barrier: from its send until the platform half has taken it, no show and no
//! schedule goes out. One that a full queue refused is sent again after a wait of a second that
//! doubles up to a minute, for as long as the app runs, by a thread that lives only then
//! ([`clear_timer`]).
//!
//! The queue is `app_local` and is reached only from code that runs inside the runtime. Every call
//! is made in a scope that nothing owns, so the end of a screen cancels none. No borrow is held
//! while a call is made or the app's code runs.

use std::cell::RefCell;
use std::mem;
use std::rc::Rc;
use std::sync::Arc;

use framebind_core::plugin::{Payload, PluginError};
use framebind_core::{Scope, UiSender, app_local, create_root_scope, ui_channel};

use self::clear_timer::{ClearAgain, ClearTimer};
use crate::answer::{Answer, in_next_delivery};
use crate::error::NotificationError;
use crate::id::NotificationId;
use crate::limits::{MAX_CHANNELS, MAX_SCHEDULE_AHEAD_MS, MAX_WAITING_SHOWS};
use crate::notification::Notification;
use crate::posted::DEFAULT_CHANNEL_ID;
use crate::{CHANNEL, wire};

pub(crate) mod clear_timer;

/// A show that waits. Its texts wipe themselves when it drops.
struct WaitingShow {
    id: NotificationId,
    notification: Notification,
    answer: Answer,
}

/// A schedule, which waits only behind a `clear` or a waiting show of its id: a show takes away
/// what its id has scheduled. Its texts wipe themselves when it drops.
struct Schedule {
    id: NotificationId,
    after_ms: u32,
    notification: Notification,
    answer: Answer,
}

/// The scope of the plugin's calls, which nothing owns, and the sender of its receiver.
#[derive(Clone)]
struct Plugin {
    scope: Scope,
    wake: UiSender<ClearAgain>,
}

/// What became of the last `clear`.
#[derive(Default)]
struct ClearState {
    /// The clears that were sent and are not answered.
    sent: usize,
    /// A full queue refused one, and none was taken since.
    is_owed: bool,
}

impl ClearState {
    /// Whether shows and schedules wait.
    fn is_barrier(&self) -> bool {
        self.sent > 0 || self.is_owed
    }
}

#[derive(Default)]
struct Inner {
    /// Made on first use.
    plugin: Option<Plugin>,
    waiting: Vec<WaitingShow>,
    /// The schedules that wait, at most one for each id, so at most `MAX_NOTIFICATIONS`.
    schedules: Vec<Schedule>,
    /// A show was sent and is not answered.
    is_showing: bool,
    /// The ids of the channels this run used, but for the default one.
    channels: Vec<&'static str>,
    clear: ClearState,
}

impl Inner {
    /// Counts the channel `id` as used, when there is room.
    fn use_channel(&mut self, id: &'static str) -> Result<(), NotificationError> {
        if id == DEFAULT_CHANNEL_ID || self.channels.contains(&id) {
            return Ok(());
        }
        // The default channel is one of them.
        if self.channels.len() + 1 >= MAX_CHANNELS {
            return Err(NotificationError::TooManyChannels);
        }
        self.channels.push(id);
        Ok(())
    }

    /// Puts a show in the queue, and hands back the one it takes the place of.
    fn wait(&mut self, show: WaitingShow) -> Result<Option<WaitingShow>, Refused> {
        let at = self.waiting.iter().position(|w| w.id == show.id);
        if at.is_none() && self.waiting.len() >= MAX_WAITING_SHOWS {
            return Err(Refused(show.answer, NotificationError::Busy));
        }
        if let Err(error) = self.use_channel(show.notification.channel_id()) {
            return Err(Refused(show.answer, error));
        }
        Ok(match at {
            Some(at) => Some(mem::replace(&mut self.waiting[at], show)),
            None => {
                self.waiting.push(show);
                None
            }
        })
    }

    /// The next show to send, when none is on its way.
    fn next_show(&mut self) -> Option<WaitingShow> {
        if self.is_showing || self.waiting.is_empty() || self.clear.is_barrier() {
            return None;
        }
        self.is_showing = true;
        Some(self.waiting.remove(0))
    }

    /// Takes the schedule that waits under `id`.
    fn take_schedule(&mut self, id: NotificationId) -> Option<Schedule> {
        let at = self.schedules.iter().position(|s| s.id == id)?;
        Some(self.schedules.remove(at))
    }

    /// Takes the schedules that nothing holds back.
    fn ready_schedules(&mut self) -> Vec<Schedule> {
        if self.clear.is_barrier() {
            return Vec::new();
        }
        let waiting = &self.waiting;
        let is_ready = |s: &mut Schedule| !waiting.iter().any(|show| show.id == s.id);
        self.schedules.extract_if(.., is_ready).collect()
    }

    /// Puts a schedule in the queue, and hands back the one it takes the place of.
    fn wait_with(&mut self, schedule: Schedule) -> Option<Schedule> {
        let replaced = self.take_schedule(schedule.id);
        self.schedules.push(schedule);
        replaced
    }
}

/// A call that was refused before it was sent.
struct Refused(Answer, NotificationError);

/// The private key of the queue's `app_local` value.
#[derive(Default)]
pub(crate) struct Queue {
    inner: RefCell<Inner>,
    timer: Arc<ClearTimer>,
}

pub(crate) fn queue() -> Rc<Queue> {
    app_local::<Queue>()
}

impl Queue {
    pub(crate) fn show(&self, id: NotificationId, notification: Notification, answer: Answer) {
        if let Err(error) = notification.posted().validate() {
            return answer.tell(Err(error.into()));
        }
        let show = WaitingShow {
            id,
            notification,
            answer,
        };
        let waits = {
            let mut inner = self.inner.borrow_mut();
            let waits = inner.wait(show);
            // The show takes away what its id has scheduled, so the schedule never goes out.
            waits.map(|replaced| (replaced, inner.take_schedule(id)))
        };
        match waits {
            Ok((replaced, schedule)) => {
                self.send_what_is_ready();
                self.tell_dropped(replaced, schedule);
            }
            Err(Refused(answer, error)) => answer.tell(Err(error)),
        }
    }

    pub(crate) fn schedule(
        &self,
        id: NotificationId,
        after_ms: u32,
        notification: Notification,
        answer: Answer,
    ) {
        if let Err(error) = notification.posted().validate() {
            return answer.tell(Err(error.into()));
        }
        if !(1..=MAX_SCHEDULE_AHEAD_MS).contains(&after_ms) {
            return answer.tell(Err(NotificationError::DelayOutOfRange));
        }
        let channel = self
            .inner
            .borrow_mut()
            .use_channel(notification.channel_id());
        if let Err(error) = channel {
            return answer.tell(Err(error));
        }
        let replaced = self.inner.borrow_mut().wait_with(Schedule {
            id,
            after_ms,
            notification,
            answer,
        });
        self.send_what_is_ready();
        self.tell_dropped(None, replaced);
    }

    pub(crate) fn remove(&self, id: NotificationId, answer: Answer) {
        let (show, schedule) = {
            let mut inner = self.inner.borrow_mut();
            let at = inner.waiting.iter().position(|w| w.id == id);
            (
                at.map(|at| inner.waiting.remove(at)),
                inner.take_schedule(id),
            )
        };
        self.call(wire::REMOVE, wire::remove(id), move |reply| {
            answer.tell(read(reply, wire::empty_reply));
        });
        self.send_what_is_ready();
        self.tell_dropped(show, schedule);
    }

    pub(crate) fn clear(&self, answer: Answer) {
        let (shows, schedules) = {
            let mut inner = self.inner.borrow_mut();
            (
                mem::take(&mut inner.waiting),
                mem::take(&mut inner.schedules),
            )
        };
        self.send_clear(Some(answer));
        self.tell_dropped(shows, schedules);
    }

    /// Sends a clear. `answer` is the app's, and `None` for one that is sent again: the app was
    /// told of the refusal.
    fn send_clear(&self, answer: Option<Answer>) {
        self.inner.borrow_mut().clear.sent += 1;
        self.call(wire::CLEAR, Vec::new(), move |reply| {
            let queue = queue();
            queue.clear_answered(matches!(reply, Err(PluginError::Busy)));
            if let Some(answer) = answer {
                answer.tell(read(reply, wire::empty_reply));
            }
        });
    }

    /// A clear was answered. One that is refused never reached the platform half. Any other answer
    /// says that it did, a failure too: the half makes that one again itself. Nothing went out
    /// between two clears that wait together, so one that is taken does for both.
    fn clear_answered(&self, is_refused: bool) {
        let is_last = {
            let clear = &mut self.inner.borrow_mut().clear;
            clear.sent -= 1;
            clear.is_owed = is_refused;
            clear.sent == 0
        };
        if !is_refused {
            self.timer.cancel();
            self.send_what_is_ready();
        } else if is_last {
            self.timer.start(&self.plugin().wake);
        }
    }

    /// Sends the clear that is owed, unless one is on its way.
    fn send_owed_clear(&self) {
        let is_due = {
            let clear = &self.inner.borrow().clear;
            clear.is_owed && clear.sent == 0
        };
        if is_due {
            self.send_clear(None);
        }
    }

    /// Sends what nothing holds back: the schedules, and the next show with the schedule behind it.
    fn send_what_is_ready(&self) {
        // The timer has no thread when the OS refused it one, or a panic ended it.
        if !self.timer.is_waiting() {
            self.send_owed_clear();
        }
        self.send_schedules();
        let next = self.inner.borrow_mut().next_show();
        let Some(show) = next else { return };
        let answer = show.answer;
        let payload = wire::show(show.id, &show.notification.posted());
        self.call(wire::SHOW, payload.finish(), move |reply| {
            let queue = queue();
            queue.inner.borrow_mut().is_showing = false;
            // Before the app's code, whose panic would leave the queue standing.
            queue.send_what_is_ready();
            answer.tell(read(reply, wire::show_reply));
        });
        self.send_schedules();
    }

    fn send_schedules(&self) {
        let ready = self.inner.borrow_mut().ready_schedules();
        for schedule in ready {
            let answer = schedule.answer;
            let notification = schedule.notification.posted();
            let payload = wire::schedule(schedule.id, schedule.after_ms, &notification);
            self.call(wire::SCHEDULE, payload.finish(), move |reply| {
                answer.tell(read(reply, wire::schedule_reply));
            });
        }
    }

    /// Answers `Dropped` for what never went out, in the next delivery: this runs inside a call of
    /// the app's.
    fn tell_dropped(
        &self,
        shows: impl IntoIterator<Item = WaitingShow>,
        schedules: impl IntoIterator<Item = Schedule>,
    ) {
        let shows = shows.into_iter().map(|show| show.answer);
        let schedules = schedules.into_iter().map(|schedule| schedule.answer);
        for answer in shows.chain(schedules) {
            self.plugin()
                .scope
                .run(|| in_next_delivery(move || answer.tell(Err(NotificationError::Dropped))));
        }
    }

    /// A call of the plugin's own, which no screen's end cancels.
    fn call(
        &self,
        method: u32,
        payload: Vec<u8>,
        on_reply: impl FnOnce(Result<Payload, PluginError>) + 'static,
    ) {
        self.plugin().scope.run(|| {
            // The plugin never cancels one, so the handle is not kept.
            CHANNEL.call(method, payload, on_reply);
        });
    }

    /// Made on first use: a root scope, so the calls and the receiver outlive the screen that made
    /// the first one.
    fn plugin(&self) -> Plugin {
        let existing = self.inner.borrow().plugin.clone();
        if let Some(plugin) = existing {
            return plugin;
        }
        let scope = create_root_scope();
        let wake = scope.run(|| ui_channel(|ClearAgain| queue().send_owed_clear()));
        let plugin = Plugin { scope, wake };
        self.inner.borrow_mut().plugin = Some(plugin.clone());
        plugin
    }

    #[cfg(test)]
    pub(crate) fn timer(&self) -> Arc<ClearTimer> {
        Arc::clone(&self.timer)
    }
}

/// The app is gone, and the timer's thread with it.
impl Drop for Queue {
    fn drop(&mut self) {
        self.timer.stop();
    }
}

/// What `reader` makes of a reply, or the call's own failure.
pub(crate) fn read<T>(
    reply: Result<Payload, PluginError>,
    reader: impl FnOnce(&[u8]) -> Result<T, NotificationError>,
) -> Result<T, NotificationError> {
    reader(&reply?)
}
