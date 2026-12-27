//! The decisions of a notifications half, over the system's notifications as a [`NoticeSurface`]:
//! what each call does, and when it is answered.

use std::any::Any;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, HalfReply, PlatformHalf, PluginError};
use framebind_text::unwind::drop_panic_payload;

use super::debts::every_id;
use super::reply::{
    abilities_reply, access_reply, empty_reply, not_on_this_system_reply, opened_reply, post_reply,
};
use super::request::{read_empty, read_remove, read_schedule, read_show};
use super::shared::{Posted, Request, Shared, to_plugin_error};
use super::work::Work;
use super::{
    ABILITIES, ACCESS, CLEAR, NoticeSurface, OPEN_SETTINGS, OnAccess, PostAnswer, REMOVE,
    REQUEST_ACCESS, SCHEDULE, SHOW, TapSink,
};
use crate::{Abilities, CHANNEL};

/// A notifications half over a [`NoticeSurface`]: a [`PlatformHalf`] on the plugin's channel that a
/// platform's half hands its calls and hooks to.
///
/// - Calls run one at a time, in the order they came. A request that does not decode, or that
///   breaks a rule of [`Notification`](crate::Notification), is `PluginError::BadMessage` and
///   reaches no surface.
/// - A [`SHOW`] first removes what its id has scheduled, and is answered `MIN_SHOW_INTERVAL_MS`
///   after its post, from the thread `framebind-notice-pace`. One that was not posted is answered
///   at once.
/// - The surface gets the title of a hidden notification and never its text, since a locked screen
///   could show it.
/// - A [`REMOVE`] or a [`CLEAR`] is answered once the surface answered. One that fails is the
///   call's error, and the engine makes it again by itself until it holds. No removal that is made
///   later takes away what was shown since.
/// - A post that lands after a removal of its id came is removed again.
/// - A method of the surface that hangs is given up on after
///   [`MAX_SURFACE_CALL_MS`](super::MAX_SURFACE_CALL_MS), and one that panics has failed. The
///   engine goes on with the next call.
///
/// `cancel` does nothing: what was posted stays, and a show cancelled before its post posts
/// nothing.
///
/// `close` removes nothing, since a notification outlives the app, and returns at once. Only when a
/// removal is owed, by a clear that failed for example, does it try that once more, and wait for it
/// at most [`MAX_CLOSE_REMOVAL_MS`](super::MAX_CLOSE_REMOVAL_MS). An engine dropped without a close
/// does the same and waits for nothing.
///
/// `Debug` shows counts only.
pub struct NoticeEngine<S: NoticeSurface> {
    pub(super) shared: Arc<Shared<S>>,
    taps: TapSink,
    /// The surface was told to start its taps, and not to stop.
    has_taps: AtomicBool,
    /// The surface was told of the close.
    has_closed: AtomicBool,
}

impl<S: NoticeSurface> NoticeEngine<S> {
    /// An engine over the surface that `make_surface` makes, which gets the sink of its taps. The
    /// engine runs nothing and starts no thread until the first call or listen.
    pub fn new(make_surface: impl FnOnce(TapSink) -> S) -> NoticeEngine<S> {
        let taps = TapSink::new();
        NoticeEngine {
            shared: Arc::new(Shared::new(make_surface(taps.clone()))),
            taps,
            has_taps: AtomicBool::new(false),
            has_closed: AtomicBool::new(false),
        }
    }

    /// The texts stay in the call's payload, which wipes itself.
    fn post(&self, mut call: HalfCall) {
        #[cfg(test)]
        self.shared.pass_post_gate();
        let read = if call.method() == SHOW {
            read_show(call.payload())
        } else {
            read_schedule(call.payload())
        };
        let (id, after_ms) = match read {
            Ok(post) => (post.id, post.after_ms),
            Err(refusal) => return call.reply(Err(refusal.into())),
        };
        let request = Request {
            id,
            after_ms,
            payload: call.take_payload(),
        };
        let reply = call.into_reply();
        match self.shared.post(request, &reply) {
            Ok(Posted::Answered(PostAnswer::Taken)) if after_ms.is_none() => {
                self.shared.answer_after_interval(id, reply);
            }
            Ok(Posted::Answered(answer)) => reply.send(Ok(post_reply(answer))),
            Ok(Posted::NotOnThisSystem) => reply.send(Ok(not_on_this_system_reply())),
            Err(error) => reply.send(Err(error)),
        }
    }

    fn remove(&self, payload: &[u8]) -> Result<Vec<u8>, PluginError> {
        let id = read_remove(payload)?;
        self.shared.remove(&[id])?;
        Ok(empty_reply())
    }

    fn clear(&self, payload: &[u8]) -> Result<Vec<u8>, PluginError> {
        read_empty(payload)?;
        self.shared.remove(&every_id())?;
        Ok(empty_reply())
    }

    fn access(&self, payload: &[u8]) -> Result<Vec<u8>, PluginError> {
        read_empty(payload)?;
        let _turn = self.shared.take_turn()?;
        let access = self
            .shared
            .on_surface(Work::Other, |surface, _| surface.access());
        access.map(access_reply).map_err(to_plugin_error)
    }

    fn open_settings(&self, payload: &[u8]) -> Result<Vec<u8>, PluginError> {
        read_empty(payload)?;
        let _turn = self.shared.take_turn()?;
        let opened = self
            .shared
            .on_surface(Work::Other, |surface, _| surface.open_settings());
        opened.map(opened_reply).map_err(to_plugin_error)
    }

    fn abilities(&self, payload: &[u8]) -> Result<Vec<u8>, PluginError> {
        read_empty(payload)?;
        let _turn = self.shared.take_turn()?;
        let system = self.shared.abilities().map_err(to_plugin_error)?;
        Ok(abilities_reply(Abilities {
            hides_on_lock_screen: false,
            schedules_while_closed: system.schedules_while_closed,
            tells_place_of_tap: system.tells_place_of_tap,
            reports_when_off: system.reports_when_off,
            asks_permission: system.asks_permission,
        }))
    }

    /// Keeps the reply for the surface's answer, which can come after this returned.
    fn request_access(&self, call: HalfCall) {
        if let Err(refusal) = read_empty(call.payload()) {
            return call.reply(Err(refusal.into()));
        }
        let turn = match self.shared.take_turn() {
            Ok(turn) => turn,
            Err(error) => return call.reply(Err(error)),
        };
        let reply = Arc::new(Mutex::new(Some(call.into_reply())));
        let for_surface = Arc::clone(&reply);
        let on_access: OnAccess = Box::new(move |access| {
            let answer = access.map(access_reply).map_err(to_plugin_error);
            answer_once(&for_surface, answer);
        });
        let asked = self.shared.on_surface(Work::Other, move |surface, _| {
            if surface.abilities().asks_permission {
                surface.request_access(on_access);
            } else {
                on_access(surface.access());
            }
            Ok(())
        });
        drop(turn);
        if let Err(error) = asked {
            answer_once(&reply, Err(to_plugin_error(error)));
        }
    }

    /// Has the surface end what it runs for taps.
    fn stop_taps(&self) {
        if self.has_taps.swap(false, Ordering::SeqCst) {
            self.shared.surface.stop_taps();
        }
    }

    /// Tells the surface of the close, then has the pace thread make what is owed, and ends the
    /// taps. Waits for nothing. The first panic of the surface's, which stops none of it.
    fn begin_close(&self) -> Result<(), Box<dyn Any + Send>> {
        self.taps.close();
        let told = catch_unwind(AssertUnwindSafe(|| {
            if !self.has_closed.swap(true, Ordering::SeqCst) {
                self.shared.surface.close();
            }
        }));
        self.shared.begin_close();
        let stopped = catch_unwind(AssertUnwindSafe(|| self.stop_taps()));
        match (told, stopped) {
            (Err(first), Err(second)) => {
                drop_panic_payload(second);
                Err(first)
            }
            (told, stopped) => told.and(stopped),
        }
    }
}

/// Sends `answer` when the call has none.
fn answer_once(reply: &Mutex<Option<HalfReply>>, answer: Result<Vec<u8>, PluginError>) {
    let reply = reply.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(reply) = reply {
        reply.send(answer);
    }
}

impl<S: NoticeSurface> PlatformHalf for NoticeEngine<S> {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    /// 1, which has the calls run in the order they came: a clear sent after a show never runs
    /// before it.
    fn concurrency(&self) -> usize {
        1
    }

    fn call(&self, call: HalfCall) {
        // For a removal that is owed while the OS refused the thread that makes it.
        self.shared.wake_pace_thread();
        let answer = match call.method() {
            SHOW | SCHEDULE => return self.post(call),
            REQUEST_ACCESS => return self.request_access(call),
            REMOVE => self.remove(call.payload()),
            CLEAR => self.clear(call.payload()),
            ACCESS => self.access(call.payload()),
            OPEN_SETTINGS => self.open_settings(call.payload()),
            ABILITIES => self.abilities(call.payload()),
            _ => Err(PluginError::UnknownMethod),
        };
        call.reply(answer);
    }

    fn listen(&self, events: HalfEvents) {
        if !self.taps.listen(events) {
            return;
        }
        if !self.has_taps.swap(true, Ordering::SeqCst) {
            self.shared.surface.start_taps();
        }
    }

    fn unlisten(&self) {
        self.taps.unlisten();
        self.stop_taps();
    }

    /// A remove or a clear that waited in the host's queue is owed all the same, and the close
    /// makes it. Anything else is dropped.
    fn unrun(&self, call: HalfCall) {
        match call.method() {
            REMOVE => {
                if let Ok(id) = read_remove(call.payload()) {
                    self.shared.note_removal(&[id]);
                }
            }
            CLEAR if read_empty(call.payload()).is_ok() => self.shared.note_removal(&every_id()),
            _ => {}
        }
    }

    /// A panic of the surface's goes on once the removals had their time.
    fn close(&self) {
        let ended = self.begin_close();
        self.shared.wait_for_removals();
        if let Err(panic) = ended {
            resume_unwind(panic);
        }
    }
}

impl<S: NoticeSurface> Drop for NoticeEngine<S> {
    fn drop(&mut self) {
        if let Err(panic) = self.begin_close() {
            drop_panic_payload(panic);
        }
    }
}

impl<S: NoticeSurface> fmt::Debug for NoticeEngine<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.shared.lock();
        f.debug_struct("NoticeEngine")
            .field("owes_removal", &state.debts.is_owed())
            .field("held_answers", &state.held.len())
            .field("running_calls", &state.jobs.len())
            .finish_non_exhaustive()
    }
}
