//! The handle of a live update, and the functions that start and end live updates.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use framebind_core::{Signal, UiSendError, UiSender};

use crate::registry::end_timer::EndTimer;
use crate::registry::{Wake, registry};
use crate::{LiveContent, LiveState, LiveUpdateError};

/// A live update an app started with [`start`].
///
/// Dropping the handle ends the live update, so a screen or a task that forgets to end one
/// cannot leave "Uploading 40%" behind. The drop needs no runtime and never calls into one: it
/// sends the live update's id to the plugin, which ends it at the next delivery. A drop after the
/// app is gone sends nothing: the platform half removes what it posted when the host closes. A drop
/// while the app's queue is full is remembered, and the plugin sends that end a second later, or
/// earlier when it runs for another reason. An end that a full queue of the host refuses is sent
/// again until it is taken.
///
/// `Debug` shows no text.
pub struct LiveUpdate {
    id: u32,
    /// Owned by the plugin's scope, so it outlives the screen that started the live update.
    state: Signal<LiveState>,
    wake: UiSender<Wake>,
    /// Wakes the plugin for an end whose send was refused.
    timer: Arc<EndTimer>,
    /// Shared with the live update's slot: set when the drop's send was refused.
    lost: Rc<Cell<bool>>,
}

impl LiveUpdate {
    pub(crate) fn new(
        id: u32,
        state: Signal<LiveState>,
        wake: UiSender<Wake>,
        timer: Arc<EndTimer>,
        lost: Rc<Cell<bool>>,
    ) -> LiveUpdate {
        LiveUpdate {
            id,
            state,
            wake,
            timer,
            lost,
        }
    }

    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    /// Replaces the content of the live update.
    ///
    /// The content is checked, then it takes the place of the one that waits to be sent. At
    /// most one show of a live update is in flight, and Android gets at most one update a second
    /// for each: updates made while a show is in flight replace each other, and the newest is
    /// sent when the answer comes, so the last state always lands.
    ///
    /// UI thread, inside the runtime.
    ///
    /// # Errors
    ///
    /// [`LiveUpdateError::Ended`] after the live update ended, was removed or was refused (its
    /// [`state`](LiveUpdate::state) says which), and [`LiveUpdateError::Content`] for content
    /// that breaks a rule. The live update goes on with its last good content then.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
    pub fn update(&self, content: LiveContent) -> Result<(), LiveUpdateError> {
        registry().update(self.id, content)
    }

    /// Ends the live update. The same as dropping the handle.
    pub fn end(self) {
        drop(self);
    }

    /// Where the live update stands. A read of a signal the handle owns: read inside a memo, an
    /// effect or a binding, it runs again when the state changes. No writable signal is handed
    /// out.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as a signal read does.
    pub fn state(&self) -> LiveState {
        self.state.get()
    }
}

impl Drop for LiveUpdate {
    fn drop(&mut self) {
        // The plugin releases the slot and sends the end. A refused send is remembered, and with
        // a full queue the timer wakes the plugin later; with the app gone nothing is left to do.
        if let Err(refused) = self.wake.send(Wake::Release(self.id)) {
            self.lost.set(true);
            if matches!(refused, UiSendError::Full(_)) {
                self.timer.start(&self.wake);
            }
        }
    }
}

/// Shows the live update's id, never a text.
impl fmt::Debug for LiveUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveUpdate")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Starts a live update: checks `content`, takes one of `MAX_LIVE_UPDATES` slots and sends the
/// first show to Android.
///
/// Every text of the content leaves the app: Android shows it outside the app and every app
/// with notification access reads it. Never put secret or private data in it. Google's rules for
/// a Live Update are in the crate docs.
///
/// UI thread, inside the runtime. The live update belongs to the plugin, not to the screen that
/// started it, so it outlives the screen until its handle is dropped or ended.
///
/// # Errors
///
/// [`LiveUpdateError::Content`] when the content breaks a rule, and
/// [`LiveUpdateError::TooManyLiveUpdates`] when `MAX_LIVE_UPDATES` live updates hold a slot. A
/// refused or removed live update keeps its slot until its handle is ended or dropped, and one
/// whose end the host's full queue refused counts until the end is taken.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
#[must_use = "a handle that is dropped ends its live update at once"]
pub fn start(content: LiveContent) -> Result<LiveUpdate, LiveUpdateError> {
    registry().start(content)
}

/// Ends every live update of the app and drops what waits to be sent; for lock, sign-out and the
/// end of a session. The state of each open handle becomes [`LiveState::Ended`]; a handle that is
/// refused or removed keeps that state. The slots stay taken until their handles are dropped.
///
/// Nothing more is needed of the app: an end-all that a full queue refuses is sent again until it is
/// taken, a second later at first and then at growing waits of at most a minute. It is sent again
/// as one end for each live update it closed, so the retry never ends a live update started after
/// `end_all`.
///
/// On Linux a live update that was shown just before stays up to half a second more, and three
/// things are out of reach: a desktop's own history, what the app posted while the portal knew it
/// by another app id (started from a terminal, say), and a post that a slow notification server
/// had not taken by then. An app that was killed leaves its live updates on screen, and on
/// GNOME on the disk, until it calls this in its next run.
///
/// UI thread, inside the runtime.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as `Channel::call` does.
pub fn end_all() {
    registry().end_all();
}
