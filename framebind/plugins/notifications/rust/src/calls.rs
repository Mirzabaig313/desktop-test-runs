//! What an app calls. Each function runs on the UI thread, inside the runtime.

use framebind_core::plugin::{CallHandle, ListenHandle, PermissionState};

use crate::answer::Answer;
use crate::error::NotificationError;
use crate::id::{NotificationId, Tap};
use crate::notification::Notification;
use crate::queue::{queue, read};
use crate::{Abilities, CHANNEL, wire};

/// Shows `notification` under `id`, in the place of what that id has on screen and scheduled.
///
/// `on_result` runs once with `Ok` when the system took the notification, about 1.25 s after its
/// post ([`MIN_SHOW_INTERVAL_MS`](crate::MIN_SHOW_INTERVAL_MS)), so do not wait for it with
/// something the user looks at. A show behind others goes out when each before it was answered, and
/// one that still waits when the app ends is lost. Where
/// [`Abilities::reports_when_off`] is false, that does not say that it shows. A refusal comes the
/// same way; nothing was sent for [`Content`](NotificationError::Content),
/// [`TooManyChannels`](NotificationError::TooManyChannels), [`Busy`](NotificationError::Busy) and
/// [`Dropped`](NotificationError::Dropped).
///
/// The notification outlives the app. [`clear`] and [`remove`] take it away, in this run or a later
/// one. UI thread, inside the runtime.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
pub fn show(
    id: NotificationId,
    notification: Notification,
    on_result: impl FnOnce(Result<(), NotificationError>) + 'static,
) {
    queue().show(id, notification, Answer::new(on_result));
}

/// Has the system show `notification` under `id` in `after_ms` from now, 1 to
/// [`MAX_SCHEDULE_AHEAD_MS`](crate::MAX_SCHEDULE_AHEAD_MS), in the place of what that id has
/// scheduled; what it has on screen stays. The text is fixed now, and the system keeps it until
/// then.
///
/// The time counts from when the platform half gets the schedule. That is at once, but for two
/// cases: behind a waiting [`show`] of the same id, which can take several seconds, and behind a
/// [`clear`] that was not taken. A schedule that still waits when the app ends is lost.
///
/// `on_result` runs once with `Ok` when the system took it. A system that schedules nothing (Linux)
/// answers [`NotOnThisSystem`](NotificationError::NotOnThisSystem) and no timer takes its place;
/// [`Abilities::schedules_while_closed`] says so before.
///
/// It never shows before its time, and it can be late. Do not count on the minute: Android shows
/// one of 10 s or more up to 3/4 of its delay late, an hour at most from Android 12 on and with no
/// such end on Android 11, and later still while the phone idles. Android drops what is scheduled
/// when it restarts. UI thread, inside the runtime.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
pub fn schedule(
    id: NotificationId,
    after_ms: u32,
    notification: Notification,
    on_result: impl FnOnce(Result<(), NotificationError>) + 'static,
) {
    queue().schedule(id, after_ms, notification, Answer::new(on_result));
}

/// Takes away what `id` has on screen, scheduled and waiting, from this run and from earlier ones.
///
/// `on_result` runs once. `Ok` says that it is gone or, on Linux, that the system was asked: the
/// desktop portal tells nobody what became of it. After an error it can be there still. UI thread,
/// inside the runtime.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
pub fn remove(id: NotificationId, on_result: impl FnOnce(Result<(), NotificationError>) + 'static) {
    queue().remove(id, Answer::new(on_result));
}

/// Takes away every notification of this plugin, shown, scheduled and waiting, from this run and
/// from earlier ones. Call it at lock and at sign-out. Live updates have their own `end_all`.
///
/// It runs after every show and schedule sent before it, and the end of the screen that called it
/// does not stop it. A show or a schedule made after it goes out after it. `on_result` runs once,
/// with what [`remove`]'s means. After [`Busy`](NotificationError::Busy) there is nothing to do:
/// the plugin sends the clear again until it is taken, and holds back what came after it. A
/// notification that the system copied, to its history or to a watch, is out of reach.
///
/// **An app that starts locked calls it at its start too.** A new run removes nothing by itself,
/// and what an earlier one left can be there: the app was ended by a crash or by the system, or the
/// system did not carry out the last removal before the app ended. An app that quits while it is
/// unlocked is asked nothing, and its notifications stay, as those of any app do; one that wants
/// them gone calls `clear` before it quits, which the plugin then finishes at the close. UI thread,
/// inside the runtime.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
pub fn clear(on_result: impl FnOnce(Result<(), NotificationError>) + 'static) {
    queue().clear(Answer::new(on_result));
}

/// Runs `on_tap` for each tap on a notification, also for the one that started the app. Call it
/// once, in the root view's build: it listens as long as the scope it was called in lives.
///
/// Two listeners both run for each tap, so a second call can lead the app to two places at once.
///
/// Until the app listens, the platform half keeps the newest tap. What a [`Tap`] is worth is in its
/// docs: it opens no lock. A message that is no valid tap runs nothing. UI thread, inside the
/// runtime.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::listen` does.
pub fn on_tap(mut on_tap: impl FnMut(Tap) + 'static) -> ListenHandle {
    CHANNEL.listen(move |event, payload| {
        if event == wire::TAPPED
            && let Some(tap) = wire::tap(payload)
        {
            on_tap(tap);
        }
    })
}

/// Asks whether the app may post, with no dialog. A system that has no such permission (Linux,
/// Windows) answers `Granted`, or `Blocked` when it says that the user turned notifications off.
///
/// The call belongs to the current scope and is cancelled when it ends, as `Channel::call` says. UI
/// thread, inside the runtime.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
pub fn access(
    on_reply: impl FnOnce(Result<PermissionState, NotificationError>) + 'static,
) -> CallHandle {
    CHANNEL.call(wire::ACCESS, Vec::new(), move |reply| {
        on_reply(read(reply, wire::access_reply));
    })
}

/// Asks the user for the permission to post, where the system has a dialog for it that it still
/// shows, and answers the state after it. Call it from a user's tap that explains why. A refusal is
/// a state, never an error. Otherwise as [`access`].
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
pub fn request_access(
    on_reply: impl FnOnce(Result<PermissionState, NotificationError>) + 'static,
) -> CallHandle {
    CHANNEL.call(wire::REQUEST_ACCESS, Vec::new(), move |reply| {
        on_reply(read(reply, wire::access_reply));
    })
}

/// Opens the system's settings for notifications. The reply is `false` when the system has no page
/// an app can open (the Mac, Linux). Call it only from a user's tap. Scope and thread as
/// [`access`].
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
pub fn open_settings(
    on_reply: impl FnOnce(Result<bool, NotificationError>) + 'static,
) -> CallHandle {
    CHANNEL.call(wire::OPEN_SETTINGS, Vec::new(), move |reply| {
        on_reply(read(reply, wire::opened_reply));
    })
}

/// Asks what this system can do with a notification. Scope and thread as [`access`].
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
pub fn abilities(
    on_reply: impl FnOnce(Result<Abilities, NotificationError>) + 'static,
) -> CallHandle {
    CHANNEL.call(wire::ABILITIES, Vec::new(), move |reply| {
        on_reply(read(reply, wire::abilities_reply));
    })
}
