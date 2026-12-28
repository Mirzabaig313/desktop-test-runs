//! The host's plugin queue and the close of the plugins.

use std::sync::Arc;
use std::time::Duration;

use super::HostCore;
use crate::plugin_halves::{CLOSE_LATE_LINE, CLOSE_REFUSED_LINE, CloseEnd, MAX_HALF_CLOSE_WAIT_MS};
use crate::plugin_native::QueueNative;

impl HostCore {
    /// The app's plugin queue, for the platform's pump thread.
    pub fn plugin_native(&self) -> Arc<QueueNative> {
        Arc::clone(&self.plugins)
    }

    /// The window is about to close for good: runs what the app registered with
    /// [`on_window_close`](framebind_core::on_window_close) and waits, for a bounded time, for the
    /// work it started. Call it on a desktop, before [`close_plugins`](Self::close_plugins), since
    /// that work can need a plugin. After `close_plugins`, and on a second call, it does nothing.
    pub fn window_closes(&mut self) {
        if !self.plugins_closed {
            self.app.window_closes();
        }
    }

    /// Closes the plugins when the process is about to end. After the queue and the halves are
    /// closed it waits up to [`MAX_HALF_CLOSE_WAIT_MS`] for each half's `close()`, so that a half
    /// can take what it shows outside the window off the screen. A half that takes longer is
    /// logged. A second call does nothing.
    ///
    /// The host's drop does not wait.
    pub fn close_plugins(&mut self) {
        if std::mem::replace(&mut self.plugins_closed, true) {
            return;
        }
        self.plugins.discard();
        let bound = Duration::from_millis(u64::from(MAX_HALF_CLOSE_WAIT_MS));
        let Some(halves) = &self.halves else {
            return;
        };
        match halves.close_and_wait(bound) {
            CloseEnd::Ran => {}
            CloseEnd::Late => (self.log)(CLOSE_LATE_LINE),
            CloseEnd::Refused => (self.log)(CLOSE_REFUSED_LINE),
        }
    }

    /// Called before the app takes its inbox, so that a later reply asks for a wake again.
    pub(super) fn clear_owed_wake(&self) {
        if let Some(halves) = &self.halves {
            halves.clear_owed();
        }
    }
}

impl Drop for HostCore {
    /// Closes the queue, which wakes the pump thread and ends pending calls with `HostGone`, then
    /// the halves. It waits for no thread. The reply of a call that still runs is dropped.
    fn drop(&mut self) {
        self.plugins.discard();
        if let Some(halves) = &self.halves {
            halves.close();
        }
    }
}
