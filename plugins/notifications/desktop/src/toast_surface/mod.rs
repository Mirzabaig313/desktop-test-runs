//! The plugin's [`NoticeSurface`] on Windows, over Windows' calls as [`Toasts`]: the order of the
//! calls, what each answer means to the engine, and how long a removal is looked at. It knows no
//! Windows, so it is tested on every system, over a fake one.
//!
//! **Nothing is written before the first notification.** A show and a schedule ask first whether
//! notifications are on, then make the app known ([`register`]), then post. No other method writes
//! to the registry: a removal reaches the toasts of an app id with no key too.
//!
//! **A removal is looked at until it is true,** in the notification center and in the schedule, for
//! at most [`MAX_REMOVAL_WAIT_MS`]. It is [`Removal::Asked`] all the same, so the engine makes it once
//! more a second later: a scheduled toast whose time has just come can be in neither of the two.
//!
//! **A post waits for an older one that is on its way** by Windows' own scheduler ([`arrivals`]), at
//! most a second after its time: it would come on top of the newer one and stay.
//!
//! **An app with no usable app id** has no notifications: a call is refused as unavailable, and a
//! removal is done, since nothing can be there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use framebind_plugin_notifications::platform::{
    LatePost, NoticeSurface, PostAnswer, PostedNotification, Removal, SurfaceError,
    SystemAbilities, TapSink,
};
use framebind_plugin_notifications::{MAX_NOTIFICATIONS, NotificationId, PermissionState};

use crate::toast_rules::content::{MIN_SCHEDULE_AHEAD_MS, Toast, toast};
use crate::toast_rules::identity::{AppId, ClassId, Program, UserRegistry, forget, register};
use crate::toast_taps::{ServedClass, TapDoor, Taps};

/// How long a removal waits between two looks at what is left, and a post between two looks at the
/// close, in milliseconds.
const LOOK_INTERVAL_MS: u32 = 25;

/// How long a removal is looked at before it has failed, in milliseconds.
const MAX_REMOVAL_WAIT_MS: u32 = 2_000;

mod arrivals;

use arrivals::Arrivals;
pub(crate) use arrivals::Waiting;

/// Windows did not do as asked. It has no place for Windows' message, which could quote a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoToast;

/// Windows' calls, or what stands for them in a test. None holds a lock that another one waits for.
///
/// Windows can carry a call out after it returned, but one program's calls in their order: a removal
/// takes no toast away that was shown after it. Microsoft's pages do not say so; a test on Windows
/// looks (`a_show_behind_a_removal_stays`). Its scheduler is not in that line ([`arrivals`]).
pub(crate) trait Toasts: UserRegistry + Send + Sync + 'static {
    /// The app id that the host gave the process.
    fn app_id(&self) -> Option<String>;

    /// The title of the app's window. It can wait for the UI thread.
    fn window_title(&self) -> Option<String>;

    /// The path of the program's file.
    fn program_path(&self) -> Option<String>;

    /// A new random class id.
    fn new_class(&self) -> Option<ClassId>;

    /// Whether the user and the machine's rules allow the app's notifications. An app that Windows
    /// does not know has none turned off.
    fn is_on(&self, app: &AppId) -> Result<bool, NoToast>;

    /// Shows a toast in the place of the one with its id.
    fn show(&self, app: &AppId, toast: &Toast<'_>) -> Result<(), NoToast>;

    /// Has Windows show a toast in `after_ms`.
    fn schedule(&self, app: &AppId, toast: &Toast<'_>, after_ms: u32) -> Result<(), NoToast>;

    /// Removes the toast of `id` from the notification center. None there is no error.
    fn remove(&self, app: &AppId, id: NotificationId) -> Result<(), NoToast>;

    /// Removes every toast of the plugin's from the notification center.
    fn remove_every(&self, app: &AppId) -> Result<(), NoToast>;

    /// The ids whose toasts the notification center has.
    fn shown(&self, app: &AppId) -> Result<Vec<NotificationId>, NoToast>;

    /// Takes the toasts of `ids` from the schedule, and says which it had of them. One that Windows
    /// did not let go can be there at the next call.
    fn unschedule(&self, app: &AppId, ids: &[NotificationId]) -> Result<Vec<Waiting>, NoToast>;

    /// Opens Windows' page for notifications.
    fn open_settings(&self) -> Result<(), NoToast>;

    /// Has Windows bring this program the calls of `class`, which go to `door`, until it is revoked.
    fn serve(&self, class: ClassId, door: Arc<dyn TapDoor>) -> Result<ServedClass, NoToast>;

    /// Takes a class back. A call that runs goes on, and its door says that it is closed.
    fn revoke(&self, served: ServedClass);

    /// Brings the app's window to the front, as far as Windows lets the program: one that is minimised
    /// is restored. It can wait for the UI thread.
    fn raise_window(&self);

    fn now(&self) -> Instant;

    fn pause(&self, time: Duration);
}

fn failed(_: NoToast) -> SurfaceError {
    SurfaceError::Failed
}

fn every_id() -> Vec<NotificationId> {
    (0..MAX_NOTIFICATIONS).map(NotificationId::new).collect()
}

/// Looks until `is_gone` says so, for [`MAX_REMOVAL_WAIT_MS`]. Once `is_hurried` it does not look
/// again.
///
/// # Errors
///
/// `is_gone` failed, or something is there still.
fn wait_until_gone<T: Toasts>(
    toasts: &T,
    is_hurried: impl Fn() -> bool,
    mut is_gone: impl FnMut(&T) -> Result<bool, NoToast>,
) -> Result<(), NoToast> {
    let start = toasts.now();
    let limit = Duration::from_millis(MAX_REMOVAL_WAIT_MS.into());
    while !is_gone(toasts)? {
        if is_hurried() || toasts.now().saturating_duration_since(start) >= limit {
            return Err(NoToast);
        }
        toasts.pause(Duration::from_millis(LOOK_INTERVAL_MS.into()));
    }
    Ok(())
}

/// Whether the notification center has none of `ids`. A look that fails proves nothing, so the next
/// one counts.
fn has_none_of(toasts: &impl Toasts, app: &AppId, ids: &[NotificationId]) -> bool {
    let shown = toasts.shown(app);
    shown.is_ok_and(|shown| !shown.iter().any(|id| ids.contains(id)))
}

/// Removes the plugin's toasts, shown and scheduled, looks until they are gone, and then removes the
/// app's keys. Each is tried, whatever became of the one before.
pub(crate) fn forget_app<T: Toasts>(toasts: &T, app: &AppId) -> Result<(), NoToast> {
    let ids = every_id();
    let has_none_scheduled = |toasts: &T| Ok(toasts.unschedule(app, &ids)?.is_empty());
    let unscheduled = wait_until_gone(toasts, || false, has_none_scheduled);
    let has_none_shown = |toasts: &T| Ok(has_none_of(toasts, app, &ids));
    let asked = toasts.remove_every(app);
    let removed = asked.and_then(|()| wait_until_gone(toasts, || false, has_none_shown));
    let forgotten = forget(toasts, app).map_err(|_| NoToast);
    unscheduled.and(removed).and(forgotten)
}

/// Windows' toasts as the plugin's notifications.
pub(crate) struct ToastSurface<T: Toasts> {
    toasts: Arc<T>,
    taps: Taps<T>,
    /// The window's title, once there was one. The host gives a window one title for its life.
    title: OnceLock<String>,
    arrivals: Mutex<Arrivals>,
    is_closing: AtomicBool,
}

impl<T: Toasts> ToastSurface<T> {
    /// A surface that tells `sink` of each tap. It writes nothing yet; a thread of its own looks
    /// whether the app has its keys, for the taps.
    pub(crate) fn new(toasts: T, sink: TapSink) -> ToastSurface<T> {
        let toasts = Arc::new(toasts);
        ToastSurface {
            taps: Taps::new(Arc::clone(&toasts), sink),
            toasts,
            title: OnceLock::new(),
            arrivals: Mutex::default(),
            is_closing: AtomicBool::new(false),
        }
    }

    /// Asked at each call: the host sets it as the app starts, and the half can be older.
    fn app(&self) -> Option<AppId> {
        AppId::checked(&self.toasts.app_id()?)
    }

    fn known_app(&self) -> Result<AppId, SurfaceError> {
        self.app().ok_or(SurfaceError::Unavailable)
    }

    fn title(&self) -> Option<String> {
        if let Some(title) = self.title.get() {
            return Some(title.clone());
        }
        let title = self.toasts.window_title()?;
        Some(self.title.get_or_init(|| title).clone())
    }

    /// Makes the app ready for a post, and for its tap. `Some` when none can be made, with its answer.
    /// A class that is not served stops no post: the next one tries again.
    fn prepare(&self, app: &AppId) -> Result<Option<PostAnswer>, SurfaceError> {
        if !self.toasts.is_on(app).map_err(failed)? {
            return Ok(Some(PostAnswer::NotificationsOff));
        }
        let program = Program {
            title: self.title(),
            path: self.toasts.program_path().ok_or(SurfaceError::Failed)?,
        };
        register(&*self.toasts, app, &program, || self.toasts.new_class())
            .map_err(|_| SurfaceError::Failed)?;
        self.taps.serve(app);
        Ok(None)
    }

    fn is_closing(&self) -> bool {
        self.is_closing.load(Ordering::SeqCst)
    }

    /// A poisoned lock is taken over: only moves of plain values run under it.
    fn arrivals(&self) -> MutexGuard<'_, Arrivals> {
        self.arrivals.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// At the close it looks once: the app waits for it.
    fn unschedule(&self, app: &AppId, ids: &[NotificationId]) -> Result<(), SurfaceError> {
        let is_gone = |toasts: &T| {
            let found = toasts.unschedule(app, ids)?;
            self.arrivals().note(ids, &found, toasts.now());
            Ok(found.is_empty())
        };
        wait_until_gone(&*self.toasts, || self.is_closing(), is_gone).map_err(failed)
    }

    /// Waits until nothing older of `id` can come any more, or until the close.
    ///
    /// # Errors
    ///
    /// The half closes: nothing is posted from now on.
    fn wait_for_older(&self, id: NotificationId) -> Result<(), SurfaceError> {
        let look = Duration::from_millis(LOOK_INTERVAL_MS.into());
        loop {
            if self.is_closing() {
                return Err(SurfaceError::Failed);
            }
            let left = self.arrivals().left(id, self.toasts.now());
            if left.is_zero() {
                return Ok(());
            }
            self.toasts.pause(left.min(look));
        }
    }
}

impl<T: Toasts> NoticeSurface for ToastSurface<T> {
    /// A tap tells its place where Windows brings this program the app's taps, and before the first
    /// notification too: that one makes them come, or fails.
    fn abilities(&self) -> SystemAbilities {
        let mut abilities = SystemAbilities::none();
        if let Some(app) = self.app() {
            abilities.schedules_while_closed = true;
            abilities.reports_when_off = true;
            abilities.tells_place_of_tap = self.taps.can_tell(&app);
        }
        abilities
    }

    /// No show pays for the look at the keys.
    fn can_schedule(&self) -> bool {
        self.app().is_some()
    }

    fn access(&self) -> Result<PermissionState, SurfaceError> {
        let app = self.known_app()?;
        Ok(if self.toasts.is_on(&app).map_err(failed)? {
            PermissionState::Granted
        } else {
            PermissionState::Blocked
        })
    }

    fn open_settings(&self) -> Result<bool, SurfaceError> {
        self.toasts.open_settings().map_err(failed)?;
        Ok(true)
    }

    /// Windows answers before this returns, so `late` has nothing to tell and drops.
    fn show(
        &self,
        id: NotificationId,
        notification: &PostedNotification<'_>,
        _late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        let app = self.known_app()?;
        if let Some(refused) = self.prepare(&app)? {
            return Ok(refused);
        }
        self.wait_for_older(id)?;
        self.toasts
            .show(&app, &toast(id, notification))
            .map_err(failed)?;
        Ok(PostAnswer::Taken)
    }

    /// The older one goes first: two toasts of one id in the schedule would both come.
    fn schedule(
        &self,
        id: NotificationId,
        after_ms: u32,
        notification: &PostedNotification<'_>,
        _late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        let app = self.known_app()?;
        if let Some(refused) = self.prepare(&app)? {
            return Ok(refused);
        }
        self.unschedule(&app, &[id])?;
        self.wait_for_older(id)?;
        self.toasts
            .schedule(&app, &toast(id, notification), after_ms)
            .map_err(failed)?;
        let ahead = Duration::from_millis(after_ms.max(MIN_SCHEDULE_AHEAD_MS).into());
        let due = self.toasts.now() + ahead;
        self.arrivals().is_scheduled(id, due);
        Ok(PostAnswer::Taken)
    }

    fn remove_shown(&self, ids: &[NotificationId]) -> Result<Removal, SurfaceError> {
        let Some(app) = self.app() else {
            return Ok(Removal::Done);
        };
        if ids.len() == MAX_NOTIFICATIONS as usize {
            self.toasts.remove_every(&app).map_err(failed)?;
        } else {
            // Each is asked for, whatever became of the one before.
            let asked = ids.iter().map(|id| self.toasts.remove(&app, *id));
            asked.fold(Ok(()), Result::and).map_err(failed)?;
        }
        let is_gone = |toasts: &T| Ok(has_none_of(toasts, &app, ids));
        wait_until_gone(&*self.toasts, || self.is_closing(), is_gone).map_err(failed)?;
        Ok(Removal::Asked)
    }

    fn remove_scheduled(&self, ids: &[NotificationId]) -> Result<(), SurfaceError> {
        match self.app() {
            Some(app) => self.unschedule(&app, ids),
            None => Ok(()),
        }
    }

    /// The class is served already, unless that failed as the app started. It stays when the app
    /// stops listening, so there is no `stop_taps`.
    fn start_taps(&self) {
        self.taps.begin();
    }

    /// A post under way goes out no more, a removal looks once, and no tap is told.
    fn close(&self) {
        self.is_closing.store(true, Ordering::SeqCst);
        self.taps.close();
    }
}

#[cfg(test)]
pub(crate) mod tests;
