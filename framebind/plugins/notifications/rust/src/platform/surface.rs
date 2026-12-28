use std::fmt;

use super::PostedNotification;
use crate::{NotificationId, PermissionState};

/// Takes the answer of [`NoticeSurface::request_access`], once, from any thread, also before that
/// method returns. Dropped uncalled, it answers the app's call as failed.
pub type OnAccess = Box<dyn FnOnce(Result<PermissionState, SurfaceError>) + Send>;

/// Why a [`NoticeSurface`] could not do what it was asked. It has no place for a message of the
/// system's, which could quote what the app posted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SurfaceError {
    /// The system has no notifications for this program. The app reads
    /// [`NotificationError::Unavailable`](crate::NotificationError::Unavailable).
    Unavailable,
    /// The system refused, failed or did not answer in time.
    Failed,
}

impl fmt::Display for SurfaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SurfaceError::Unavailable => "the system has no notifications for this program",
            SurfaceError::Failed => "the system did not carry out the call",
        })
    }
}

impl std::error::Error for SurfaceError {}

/// What the system can do for the app: the fields of [`Abilities`](crate::Abilities) but for
/// `hides_on_lock_screen`. No system that has a half in Rust can keep one notification off a locked
/// screen for certain, so the engine answers that it cannot, and hands over no text that a locked
/// screen must not show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SystemAbilities {
    /// [`Abilities::schedules_while_closed`](crate::Abilities::schedules_while_closed). Where it is
    /// false no [`schedule`](NoticeSurface::schedule) is made.
    pub schedules_while_closed: bool,
    /// [`Abilities::tells_place_of_tap`](crate::Abilities::tells_place_of_tap).
    pub tells_place_of_tap: bool,
    /// [`Abilities::reports_when_off`](crate::Abilities::reports_when_off).
    pub reports_when_off: bool,
    /// [`Abilities::asks_permission`](crate::Abilities::asks_permission). Where it is false no
    /// [`request_access`](NoticeSurface::request_access) is made.
    pub asks_permission: bool,
}

impl SystemAbilities {
    /// Nothing. A surface sets the fields that hold.
    pub const fn none() -> SystemAbilities {
        SystemAbilities {
            schedules_while_closed: false,
            tells_place_of_tap: false,
            reports_when_off: false,
            asks_permission: false,
        }
    }
}

/// What the system made of a [`NoticeSurface::show`] or a [`NoticeSurface::schedule`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PostAnswer {
    /// The system took it. Where [`SystemAbilities::reports_when_off`] is false this does not say
    /// that it shows.
    Taken,
    /// The user turned the app's notifications off. Nothing was posted.
    NotificationsOff,
    /// The user turned the notification's channel off. Nothing was posted.
    ChannelOff,
}

/// What a [`NoticeSurface::remove_shown`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Removal {
    /// Nothing of `ids` is on screen. The engine asks once more a second later for the ids that it
    /// posted in this run, since a post can still be on its way.
    Done,
    /// The system was asked, and may carry it out before a post that was made earlier, which then
    /// stays. The engine asks once more a second later for every id. In both cases one that was
    /// shown again by then is left out.
    Asked,
}

/// The system's notifications, as [`NoticeEngine`](super::NoticeEngine) posts and removes them.
///
/// **Names.** A surface names a notification by its [`NotificationId`] and a prefix of the plugin's
/// own, the same in every run and version of the app, so that a removal reaches what an earlier run
/// left. It touches nobody else's notifications.
///
/// **Threads and time.** `start_taps`, `stop_taps` and `close` run on the host's control thread,
/// which every half of the app shares, and must return at once. Every other method runs on a thread
/// that the engine starts for that one call (a removal on the engine's own when the system starts
/// none), never on the UI thread, the main thread or a thread with an event loop. So nothing set up
/// on the thread, such as a COM apartment, is there for the next method. Each may block, for a time
/// that the surface bounds, 2 seconds as a rule, since every call of the app waits behind it. After
/// [`MAX_SURFACE_CALL_MS`](super::MAX_SURFACE_CALL_MS) the engine gives up on one, and the app's
/// call fails. The surface drops on whichever thread lets go of it last.
///
/// **One at a time, with two exceptions.** Other methods run beside one that the engine gave up on
/// and that still hangs, and at the close a removal can run beside any other method. So a surface
/// holds no lock of its own while it waits for the system, or its removals wait for that lock too.
///
/// **Locks.** The engine holds none while a method runs, so a surface may wait for a callback of
/// the system's that uses its [`LatePost`], its [`OnAccess`] or its [`TapSink`](super::TapSink).
///
/// **Errors.** Each says that the system did not do it, as far as the surface knows. A panic counts
/// as [`SurfaceError::Failed`]. What a method gave up on has to be over when it returns, but for a
/// post, which has its [`LatePost`]: a removal that the system carries out later still, behind a
/// newer post, would take that one away.
pub trait NoticeSurface: Send + Sync + 'static {
    /// What the system can do for this app now. The engine relies on each field. A surface that has
    /// to ask the system keeps the answer, and says "no" to what it cannot find out.
    fn abilities(&self) -> SystemAbilities;

    /// [`SystemAbilities::schedules_while_closed`] alone, which the engine asks before every
    /// schedule and before a show within a second of a removal of its id. Override it when the
    /// other abilities cost a look at the system.
    fn can_schedule(&self) -> bool {
        self.abilities().schedules_while_closed
    }

    /// Whether the app may post, with no dialog. `Granted` where the system has no such permission,
    /// or `Blocked` where it says that the user turned notifications off.
    ///
    /// # Errors
    ///
    /// The app's call fails with it.
    fn access(&self) -> Result<PermissionState, SurfaceError>;

    /// Has the system ask the user, and gives `on_access` what is allowed then. It must return
    /// without waiting for the user: the calls behind it, a clear among them, wait for its return.
    fn request_access(&self, on_access: OnAccess) {
        on_access(self.access());
    }

    /// Opens the system's settings for the app's notifications. Returns whether there is such a
    /// page.
    ///
    /// # Errors
    ///
    /// The app's call fails with it.
    fn open_settings(&self) -> Result<bool, SurfaceError> {
        Ok(false)
    }

    /// Posts `notification` under `id`, replacing what `id` has on screen, and returns once the
    /// system took it. The engine has removed what `id` had scheduled.
    ///
    /// # Errors
    ///
    /// What `id` had on screen can still be there. A surface that gives up waiting for the system
    /// hands `late` to the system's callback, which tells the engine if the post lands after all.
    /// Until that value is used or dropped, and this method returned, the engine posts nothing more
    /// under `id`. A surface that knows the system's answer drops `late`. What the system still
    /// does with a post then has to come before any later post, and within a second of the next
    /// removal, whose second look finds it.
    fn show(
        &self,
        id: NotificationId,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError>;

    /// Has the system show `notification` under `id` in `after_ms`, also when the app is closed,
    /// replacing what `id` has scheduled. What `id` has on screen stays until then. Called only
    /// where the abilities say `schedules_while_closed`.
    ///
    /// # Errors
    ///
    /// As [`show`](NoticeSurface::show).
    fn schedule(
        &self,
        id: NotificationId,
        after_ms: u32,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        let _ = (id, after_ms, notification, late);
        Err(SurfaceError::Failed)
    }

    /// Removes what `ids` have on screen, from this run and from earlier ones, and nothing they
    /// have scheduled. An id with nothing there is no error. A clear gives every id there is.
    ///
    /// A surface whose system removes after the call returned, and which can read what is on
    /// screen, waits until it is gone, within its bound. One that cannot tell answers
    /// [`Removal::Asked`].
    ///
    /// # Errors
    ///
    /// Something of `ids` may be on screen. The engine asks again by itself, after a second and
    /// then after waits that double to a minute, until it holds or the app ends. So where there is
    /// nothing that could show a notification, a surface answers [`Removal::Done`].
    fn remove_shown(&self, ids: &[NotificationId]) -> Result<Removal, SurfaceError>;

    /// Removes what `ids` have scheduled, from this run and from earlier ones, and nothing they
    /// have on screen. `Ok` says that none of it shows any more. A surface whose system schedules
    /// nothing answers `Ok(())`.
    ///
    /// # Errors
    ///
    /// As [`remove_shown`](NoticeSurface::remove_shown).
    fn remove_scheduled(&self, ids: &[NotificationId]) -> Result<(), SurfaceError>;

    /// The app listens for taps from now on. A surface that has to run something for them starts
    /// it. A tap can come before this: the sink keeps it.
    fn start_taps(&self) {}

    /// The app no longer listens, or the half closes: ends what `start_taps` began. Called once for
    /// each `start_taps`.
    fn stop_taps(&self) {}

    /// The half closes. The engine makes its last removals after this, and the app waits for them
    /// at most [`MAX_CLOSE_REMOVAL_MS`](super::MAX_CLOSE_REMOVAL_MS): a surface that delays a
    /// removal, or waits for something else, cuts that short from now on. It removes nothing
    /// itself. Called once, also before the drop of an engine that was not closed.
    fn close(&self) {}
}

/// Tells the engine of a post that landed after its [`show`](NoticeSurface::show) or its
/// [`schedule`](NoticeSurface::schedule) gave up on it. A surface hands it to the system's
/// callback, which owns it, and does not store it in itself.
///
/// It keeps the engine's state and the surface alive until it drops, so that a late post is removed
/// even after the app closed the half. Its drop can then drop the surface, on the system's thread,
/// so the callback has to catch a panic around it.
pub struct LatePost {
    post: Box<dyn Landing>,
}

/// Its drop says that the post is over.
pub(super) trait Landing: Send {
    fn landed(&self);
}

impl LatePost {
    pub(super) fn new(post: impl Landing + 'static) -> LatePost {
        LatePost {
            post: Box::new(post),
        }
    }

    /// The system took the post, or may have. If its id was removed since, the engine removes it
    /// again at once; otherwise this does nothing. Any thread; it does not wait.
    pub fn landed(self) {
        self.post.landed();
    }
}

impl fmt::Debug for LatePost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LatePost").finish_non_exhaustive()
    }
}
