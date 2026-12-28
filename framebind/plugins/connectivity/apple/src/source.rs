//! The plugin's [`NetworkSource`] over path monitors.
//!
//! One lock guards the watch's monitor. `start` makes the monitor under it, so a stop from that
//! monitor's own callback finds the monitor to end. No path callback takes the lock, and a monitor
//! drops with it free.

use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_core::plugin::PluginError;
use framebind_plugin_connectivity::Connectivity;
use framebind_plugin_connectivity::platform::{NetworkSource, OnChange};

use crate::reading::{PathReading, connectivity_of};

/// The longest a `state` call waits for the first path of its own monitor. After it the call
/// answers [`PluginError::Missing`].
pub(crate) const MAX_FIRST_PATH_WAIT_MS: u64 = 2_000;

/// Called with each path, one call at a time, the newest last.
pub(crate) type OnPath = Box<dyn Fn(PathReading) + Send + Sync>;

/// A running path monitor. Dropping it ends it without waiting for a callback, so one more can come
/// after the drop, and the drop may run inside a callback.
pub(crate) trait Monitor: Send {}

pub(crate) trait Paths: Send + Sync {
    /// Starts a monitor that gives `on_path` the current path and then each change, on a thread of
    /// the platform's. A call can come before this returns, but never inside this call. `None` when
    /// the platform makes no monitor.
    fn watch(&self, on_path: OnPath) -> Option<Box<dyn Monitor>>;
}

/// One monitor while the engine watches, and one for each read while it does not. Dropping the
/// source ends the watch's monitor.
pub(crate) struct PathSource {
    /// Declared before `paths`, so it ends first when the source drops: `paths` holds the queue the
    /// monitor runs on.
    watching: Mutex<Option<Box<dyn Monitor>>>,
    paths: Box<dyn Paths>,
    first_path_wait: Duration,
}

impl PathSource {
    pub(crate) fn new(paths: Box<dyn Paths>, first_path_wait: Duration) -> PathSource {
        PathSource {
            watching: Mutex::new(None),
            paths,
            first_path_wait,
        }
    }

    /// A poisoned lock is taken over: only the platform's calls run under it, so the slot is whole.
    fn watching(&self) -> MutexGuard<'_, Option<Box<dyn Monitor>>> {
        self.watching.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl NetworkSource for PathSource {
    fn read(&self) -> Result<Connectivity, PluginError> {
        // Holds the first path only. A later one finds the channel full, or its receiver gone.
        let (first, path) = sync_channel(1);
        let monitor = self
            .paths
            .watch(Box::new(move |path| {
                let _ = first.try_send(path);
            }))
            .ok_or(PluginError::Missing)?;
        let path = path.recv_timeout(self.first_path_wait);
        drop(monitor);
        path.ok()
            .and_then(connectivity_of)
            .ok_or(PluginError::Missing)
    }

    fn start(&self, on_change: OnChange) -> Result<(), PluginError> {
        // `on_change` stays here until the lock is free. When `watch` fails it drops only this copy
        // under the lock, not what the engine put in it.
        let report = Arc::clone(&on_change);
        let on_path: OnPath = Box::new(move |path| report(connectivity_of(path)));
        let mut watching = self.watching();
        let monitor = self.paths.watch(on_path).ok_or(PluginError::Missing)?;
        let replaced = watching.replace(monitor);
        drop(watching);
        drop(replaced);
        Ok(())
    }

    fn stop(&self) {
        let monitor = self.watching().take();
        drop(monitor);
    }
}
