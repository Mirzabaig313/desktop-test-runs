//! The plugin's [`NoticeSurface`] on Linux, over the desktop portal's
//! `org.freedesktop.portal.Notification`. `framebind_portal`'s module `notification` makes the
//! calls, waits for at most
//! [`MAX_NOTIFY_CALL_MS`](framebind_portal::notification::MAX_NOTIFY_CALL_MS) in each, and holds a
//! removal back until its post is old enough.
//!
//! **A removal proves nothing about the screen,** so it is [`Removal::Asked`], and the engine makes
//! it twice.
//!
//! **A post that its show gave up on** can land later. The thread `framebind-notice-late` waits for
//! its answer and tells the engine, one for each id at most. Until then the engine posts nothing
//! more under the id, and its removal fails and is made again.
//!
//! **A tap** reaches the app through [`Taps`], where the desktop can call it and the portal has a
//! registry for app ids. Only then does a post have an action, and the abilities say the same.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use framebind_plugin_notifications::platform::{
    LatePost, NoticeSurface, PostAnswer, PostedNotification, Removal, SurfaceError,
    SystemAbilities, TapSink,
};
use framebind_plugin_notifications::{MAX_NOTIFICATIONS, NotificationId, PermissionState};
use framebind_portal::notification::{
    ConnectionLife, LateAnswer, Notices, RemovalAnswer, ShowAnswer,
};
use framebind_text::unwind::drop_panic_payload;

mod notice;
#[cfg(test)]
pub(crate) mod tests;

use crate::taps::Taps;
use notice::notice;

/// One for each id, whose number is its slot.
const SLOTS: usize = MAX_NOTIFICATIONS as usize;

const LATE_THREAD: &str = "framebind-notice-late";

/// Another one would not reach what an earlier version of the app left on screen.
const NAME_PREFIX: &str = "framebind-notice";

pub(crate) struct PortalSurface {
    notices: Arc<Notices<SLOTS>>,
    taps: Taps,
    #[cfg(test)]
    refuses_threads: bool,
}

impl PortalSurface {
    /// Connects to nothing.
    pub(crate) fn new(taps: TapSink) -> PortalSurface {
        let notices = Notices::new(NAME_PREFIX, ConnectionLife::PerCall, drop_panic_payload);
        PortalSurface::over(notices, Taps::new(taps))
    }

    pub(crate) fn over(notices: Notices<SLOTS>, taps: Taps) -> PortalSurface {
        PortalSurface {
            notices: Arc::new(notices),
            taps,
            #[cfg(test)]
            refuses_threads: false,
        }
    }

    /// Waits for the answer of a post on a thread of its own, and tells the engine when it landed,
    /// or may have because the portal or the connection went first. `late` drops once nothing of
    /// the post can come any more, or the half closed.
    ///
    /// With no thread to be had it waits here: a `late` that dropped now would let a newer post go
    /// out ahead of this one.
    fn wait_for_late(&self, answer: Box<LateAnswer<SLOTS>>, late: LatePost) {
        let body = Box::new(move || {
            if answer.wait() {
                late.landed();
            }
        });
        if let Err(body) = self.start_late_thread(body) {
            run_caught(body);
        }
    }

    /// # Errors
    ///
    /// Gives `body` back when the system starts no thread.
    fn start_late_thread(&self, body: Body) -> Result<(), Body> {
        #[cfg(test)]
        if self.refuses_threads {
            return Err(body);
        }
        // A thread that was not started drops what it was given, so it gets only a share.
        let shared = Arc::new(Mutex::new(Some(body)));
        let for_thread = Arc::clone(&shared);
        let started = thread::Builder::new()
            .name(LATE_THREAD.to_owned())
            .spawn(move || {
                if let Some(body) = take_body(&for_thread) {
                    run_caught(body);
                }
            });
        match started {
            Ok(_) => Ok(()),
            Err(_) => take_body(&shared).map_or(Ok(()), Err),
        }
    }
}

type Body = Box<dyn FnOnce() + Send>;

/// No code runs under this lock, so a poisoned one is taken over.
fn take_body(shared: &Mutex<Option<Body>>) -> Option<Body> {
    shared.lock().unwrap_or_else(PoisonError::into_inner).take()
}

fn run_caught(body: Body) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(body)) {
        drop_panic_payload(payload);
    }
}

fn slot(id: NotificationId) -> usize {
    // Below `MAX_NOTIFICATIONS`, as every id is.
    id.number() as usize
}

impl NoticeSurface for PortalSurface {
    /// Whether the app is told of a tap depends on what is installed, on who has its name, and on
    /// the portal: one with no registry for app ids gets no action.
    fn abilities(&self) -> SystemAbilities {
        let mut abilities = SystemAbilities::none();
        abilities.tells_place_of_tap = self.taps.can_tell() && self.notices.has_registry();
        abilities
    }

    /// Overridden so that no show pays for the looks of [`abilities`](NoticeSurface::abilities).
    fn can_schedule(&self) -> bool {
        false
    }

    /// There is no permission, and the portal tells no app whether its notifications show.
    fn access(&self) -> Result<PermissionState, SurfaceError> {
        Ok(PermissionState::Granted)
    }

    fn show(
        &self,
        id: NotificationId,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        let mut notice = notice(notification);
        notice.tap_action = self.taps.action(id, notification.place);
        match self.notices.show(slot(id), &notice) {
            ShowAnswer::Shown => Ok(PostAnswer::Taken),
            ShowAnswer::NotificationsOff => Ok(PostAnswer::NotificationsOff),
            ShowAnswer::Late(answer) => {
                self.wait_for_late(answer, late);
                Err(SurfaceError::Failed)
            }
            _ => Err(SurfaceError::Failed),
        }
    }

    fn remove_shown(&self, ids: &[NotificationId]) -> Result<Removal, SurfaceError> {
        let slots: Vec<usize> = ids.iter().copied().map(slot).collect();
        match self.notices.remove_each(&slots) {
            RemovalAnswer::Asked(_) | RemovalAnswer::Done => Ok(Removal::Asked),
            RemovalAnswer::NothingToRemove => Ok(Removal::Done),
            _ => Err(SurfaceError::Failed),
        }
    }

    /// The portal schedules nothing.
    fn remove_scheduled(&self, _ids: &[NotificationId]) -> Result<(), SurfaceError> {
        Ok(())
    }

    fn start_taps(&self) {
        self.taps.start();
    }

    fn stop_taps(&self) {
        self.taps.stop();
    }

    /// A show under way posts nothing more, no late answer is waited for, and a removal is held
    /// back for at most 200 ms, which leaves it time within the engine's 250.
    fn close(&self) {
        self.taps.close();
        self.notices.close();
    }
}
