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
/// Dropping the handle ends the live update, so a screen that forgets to end one cannot leave
/// "Uploading 40%" behind. The drop needs no runtime: the plugin ends the live update at the next
/// delivery, or a second later when the app's queue is full. An end that a full queue of the host
/// refuses is sent again until it is taken. After the app is gone a drop does nothing: the platform
/// half removes what it posted when the host closes.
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
    /// Android gets at most one update a second for each live update: updates made while a show is
    /// in flight replace each other, and the newest is sent when the answer comes, so the last
    /// state always lands.
    ///
    /// # Errors
    ///
    /// [`LiveUpdateError::Ended`] after the live update ended, was removed or was refused (its
    /// [`state`](LiveUpdate::state) says which), and [`LiveUpdateError::Content`] for content that
    /// breaks a rule. The live update goes on with its last good content then.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
    pub fn update(&self, content: LiveContent) -> Result<(), LiveUpdateError> {
        registry().update(self.id, content)
    }

    /// Ends the live update. The same as dropping the handle.
    pub fn end(self) {
        drop(self);
    }

    /// Where the live update stands. This reads a signal: inside a memo, an effect or a binding it
    /// runs again when the state changes.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
    pub fn state(&self) -> LiveState {
        self.state.get()
    }
}

impl Drop for LiveUpdate {
    fn drop(&mut self) {
        // The plugin releases the slot and sends the end. With a full queue the timer wakes the
        // plugin later; with the app gone nothing is left to do.
        if let Err(refused) = self.wake.send(Wake::Release(self.id)) {
            self.lost.set(true);
            if matches!(refused, UiSendError::Full(_)) {
                self.timer.start(&self.wake);
            }
        }
    }
}

impl fmt::Debug for LiveUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveUpdate")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Starts a live update: checks `content`, takes one of `MAX_LIVE_UPDATES` slots and sends the
/// first show.
///
/// Every text of the content leaves the app and is read by every app with notification access.
/// Never put secret or private data in it.
///
/// The live update outlives the screen that started it, until its handle is dropped or ended.
/// Android allows one for a status that is ongoing, started by the user and limited in time
/// (navigation, a call, a delivery, an upload), and not for an ad, a chat message or an alert.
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
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
#[must_use = "a handle that is dropped ends its live update at once"]
pub fn start(content: LiveContent) -> Result<LiveUpdate, LiveUpdateError> {
    registry().start(content)
}

/// Ends every live update of the app and drops what waits to be sent. Call it at lock and at
/// sign-out. The state of each open handle becomes [`LiveState::Ended`]. The slots stay taken until
/// their handles are dropped.
///
/// There is nothing to repeat: an end-all that a full queue refuses is sent again until it is
/// taken, after a second at first and then at growing waits of at most a minute. The retry never
/// ends a live update that was started after `end_all`.
///
/// An app that was killed leaves its live updates on screen, and on GNOME on the disk, until it
/// calls this in its next run.
///
/// On Linux a live update that was shown just before stays up to half a second more, and three
/// things are out of reach: a desktop's own history, what the app posted while the portal knew it
/// by another app id (started from a terminal, say), and a post that a slow notification server had
/// not taken by then.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
pub fn end_all() {
    registry().end_all();
}
