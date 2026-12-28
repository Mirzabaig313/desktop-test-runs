use std::fmt;

use framebind_core::plugin::PluginError;

use super::{PostedContent, ShowReply};
use crate::Access;

/// Takes the answer of [`LiveSurface::request_notifications`], once, from any thread, also before
/// that method returns. Dropped uncalled, it answers the app's call as failed.
pub type OnAccess = Box<dyn FnOnce(Result<Access, PluginError>) + Send>;

/// What a removal did ([`LiveSurface::end`], [`LiveSurface::end_all`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Removal {
    /// Nothing of it is on screen.
    Done,
    /// The platform was asked, and may carry it out before a post that was made earlier, which then
    /// stays. The engine asks once more a second later, unless another live update shows something
    /// in the slot by then.
    Asked,
}

/// The platform's live statuses, as [`LiveUpdateEngine`](super::LiveUpdateEngine) posts and removes
/// them.
///
/// A live update has a `slot`, 0 to `MAX_LIVE_UPDATES - 1`, by which the surface names what it
/// posts: a show in a slot replaces what the slot holds. The names are the same in every run of the
/// app, so [`end_all`](LiveSurface::end_all) also reaches what an earlier run left.
///
/// **Threads.** No method runs on the host's control thread or the UI thread, so each may block,
/// for a time the surface bounds: the calls behind it wait. The threads end when they are idle and
/// others take their place, so a surface keeps nothing it set up on a thread, such as a COM
/// apartment, from one method to the next. The surface drops on whichever thread lets go of it
/// last.
///
/// **One at a time, with one exception.** `show`, `end` and `end_all` never overlap, except at the
/// close: `end_all` may then run while a `show`, `end` or `end_all` still does, so that a stuck
/// call does not keep the rest on screen. What such a show posts is removed after it. A surface
/// that holds a lock of its own across the platform call in `show` makes `end_all` wait for that
/// lock, and the overlap then gains nothing.
///
/// **Locks.** The engine calls every method with no lock of its own held, so a surface may wait for
/// a callback of the platform's that uses its [`LatePost`] or its [`OnAccess`].
///
/// **Errors.** An error is the call's answer: [`PluginError::Missing`] where the platform has no
/// live statuses at all, so the app reads `Refusal::Unavailable`; `PluginError::Plugin` with a
/// fixed message for any other failure. A platform that has notifications but shows none for this
/// app answers a show [`Outcome::NotificationsOff`](super::Outcome::NotificationsOff), and a
/// removal [`Removal::Done`].
pub trait LiveSurface: Send + Sync + 'static {
    /// What the platform allows now.
    fn access(&self) -> Result<Access, PluginError>;

    /// Asks the user for the permission to post notifications, where the platform has a dialog for
    /// it, and gives `on_access` what is allowed then. It must return without waiting for the user:
    /// the calls behind it, an end-all among them, wait for its return.
    fn request_notifications(&self, on_access: OnAccess);

    /// Opens the system page where the user allows live updates for the app. Returns whether there
    /// is such a page.
    fn open_promotion_settings(&self) -> Result<bool, PluginError>;

    /// Whether what it posts for `LockScreen::Hidden` stays off a locked screen for certain. A
    /// surface whose platform has no such setting, or takes it as a hint, answers false, and gets
    /// only the title and the progress of a hidden live update, on the unlocked screen too. Asked
    /// before each show; answers at once.
    fn keeps_off_lock_screen(&self) -> bool;

    /// Whether the system itself removes a post once its `stale_after_ms` passed with no newer one.
    /// Where it does not, the engine removes it then, while the app runs, and answers the live
    /// update's next show [`Outcome::Removed`](super::Outcome::Removed). Marking a post as old, as
    /// ActivityKit's `staleDate` does, is not removing it. Asked after each show; answers at once.
    fn removes_stale_posts(&self) -> bool {
        false
    }

    /// Posts `content` in `slot`, replacing what the slot holds, and returns once the platform took
    /// it. `is_first` is true until the live update has been shown once: raise a banner or a sound
    /// for that show alone.
    ///
    /// - [`Outcome::Removed`](super::Outcome::Removed): the live update is over for the app, by the
    ///   user or the system, and nothing was posted. The engine ends the slot at once, since what
    ///   the system ended can still be on the lock screen, and the slot is free.
    /// - `NotificationsOff` or `ChannelOff`: nothing was posted. An earlier post of the slot may
    ///   still be on screen, and is ended when the app ends it.
    /// - An error: nothing is known to be on screen. When the first show fails, the engine ends the
    ///   slot at once; when a later one fails, the earlier post stays until its end. A panic counts
    ///   as an error.
    ///
    /// A surface that gives up waiting for its platform returns an error, and its completion calls
    /// [`late.landed()`](LatePost::landed) if the post lands after all. A surface that returns
    /// after the platform's answer drops `late`.
    fn show(
        &self,
        slot: usize,
        is_first: bool,
        content: &PostedContent<'_>,
        late: LatePost,
    ) -> Result<ShowReply, PluginError>;

    /// Removes what `slot` holds, posted or waiting to be. [`Removal::Done`] says that it is off
    /// the screen, or that the slot held nothing. A surface whose platform removes after the call
    /// returned, and which can read back what is shown, waits for that within its bound. One that
    /// cannot tell whether the removal came after every post before it answers [`Removal::Asked`].
    ///
    /// # Errors
    ///
    /// The slot may still be on screen. The engine asks again by itself, a second later at first
    /// and then at growing waits of at most a minute, until it succeeds or the half closes, and at
    /// once with any call of the app. The slot goes to no other live update before that. At the
    /// close it asks once.
    fn end(&self, slot: usize) -> Result<Removal, PluginError>;

    /// Removes what every slot holds, what an earlier run of the app left included. Answers and
    /// errors as [`end`](LiveSurface::end), for every slot.
    fn end_all(&self) -> Result<Removal, PluginError>;
}

/// Tells the engine of a post that landed after its [`show`](LiveSurface::show) gave up on it. A
/// surface hands it to the platform's completion, which owns it, and does not store it in itself.
///
/// It keeps the engine's state and the surface alive until it drops, so that a late post is removed
/// even after the app closed the half. Its drop can then drop the surface, on the platform's
/// thread, so the completion has to catch a panic around it.
pub struct LatePost {
    landed: Box<dyn FnOnce() + Send>,
}

impl LatePost {
    pub(super) fn new(landed: impl FnOnce() + Send + 'static) -> LatePost {
        LatePost {
            landed: Box::new(landed),
        }
    }

    /// The platform took the post. When its live update ended meanwhile, the slot is ended, also
    /// when another live update has the slot by then: that one is on screen again with its next
    /// show. While the live update goes on this does nothing. Any thread; it does not wait.
    pub fn landed(self) {
        (self.landed)();
    }
}

impl fmt::Debug for LatePost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LatePost").finish_non_exhaustive()
    }
}
