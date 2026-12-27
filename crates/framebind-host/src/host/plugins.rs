//! The host's plugins: the queue its platform side takes, the wake's flag, and the close, with its
//! bounded wait for the platform halves or without.

use std::sync::Arc;
use std::time::Duration;

use super::HostCore;
use crate::plugin_halves::{CLOSE_LATE_LINE, CLOSE_REFUSED_LINE, CloseEnd, MAX_HALF_CLOSE_WAIT_MS};
use crate::plugin_native::QueueNative;

impl HostCore {
    /// The app's plugin queue, handed to the platform side: the host's pump thread waits on it,
    /// and replies and events go to its bridge from any thread.
    pub fn plugin_native(&self) -> Arc<QueueNative> {
        Arc::clone(&self.plugins)
    }

    /// The plugins' part of a close that ends the process, on the UI thread: closes the plugin
    /// queue and the platform halves as the host's drop does, then waits at most
    /// [`MAX_HALF_CLOSE_WAIT_MS`] until each half's `close()` has returned: the time a half has to
    /// take what it shows outside the app's window off the screen. A half still in a hook at the
    /// bound is left there, and one fixed line says so, as one does when the OS refused the halves'
    /// thread and no `close()` ran. No wait with no half registered, nor in a second call.
    ///
    /// For a host whose process ends right after (the desktops, the Mac). The host's drop alone
    /// waits for nothing.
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

    /// Before the app takes the bridge's inbox: a platform half's reply after this asks a
    /// wake again (see `plugin_halves`, "The wake"). An atomic store: no heap.
    pub(super) fn clear_owed_wake(&self) {
        if let Some(halves) = &self.halves {
            halves.clear_owed();
        }
    }
}

impl Drop for HostCore {
    /// Closes the plugin queue: the host's pump thread wakes and finds it closed, what is queued
    /// is dropped, and pending calls end with `HostGone`. The queue and its bridge live on while
    /// a platform handle holds them, refusing everything. Then closes the platform halves'
    /// router, which waits for no thread: a half's call still running keeps its thread until it
    /// returns, and its reply is dropped.
    fn drop(&mut self) {
        self.plugins.discard();
        if let Some(halves) = &self.halves {
            halves.close();
        }
    }
}
