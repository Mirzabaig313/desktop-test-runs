//! The plugin's [`NetworkSource`] over path monitors: when one starts, how long a read waits for
//! its first path, and when it ends.
//!
//! One lock guards the monitor of the watch. `start` makes the monitor under it, so a stop from
//! that monitor's own callback finds the monitor to end. No path callback takes it, and a monitor
//! drops with it free.

use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_core::plugin::PluginError;
use framebind_plugin_connectivity::Connectivity;
use framebind_plugin_connectivity::platform::{NetworkSource, OnChange};

use crate::reading::{PathReading, connectivity_of};

/// The longest a `state` call waits for the first path of its own monitor, in milliseconds. With
/// none in that time the call answers [`PluginError::Missing`].
pub(crate) const MAX_FIRST_PATH_WAIT_MS: u64 = 2_000;

/// What a monitor calls with each path, one call at a time, the newest last.
pub(crate) type OnPath = Box<dyn Fn(PathReading) + Send + Sync>;

/// A path monitor that runs. Dropping it ends it without waiting for a callback, so one more can
/// come after the drop, and the drop may run inside a callback.
pub(crate) trait Monitor: Send {}

/// The platform's path monitors.
pub(crate) trait Paths: Send + Sync {
    /// Starts a monitor that gives `on_path` the current path and then each change, on a thread
    /// of the platform's: before this returns too, but never inside this call. Returns promptly;
    /// `None` when the platform makes no monitor.
    fn watch(&self, on_path: OnPath) -> Option<Box<dyn Monitor>>;
}

/// The device's network over [`Paths`]: one monitor while the engine watches, and one for each
/// read while it does not. Dropped with a start in effect, it ends that monitor.
pub(crate) struct PathSource {
    /// The watch's monitor, from `start` to `stop`. Declared before `paths`, so it ends first
    /// when the source drops: `paths` holds the queue the monitor runs on.
    watching: Mutex<Option<Box<dyn Monitor>>>,
    paths: Box<dyn Paths>,
    first_path_wait: Duration,
}

impl PathSource {
    /// A source over `paths` whose reads wait at most `first_path_wait`. It starts nothing.
    pub(crate) fn new(paths: Box<dyn Paths>, first_path_wait: Duration) -> PathSource {
        PathSource {
            watching: Mutex::new(None),
            paths,
            first_path_wait,
        }
    }

    /// A poisoned lock is taken over: the platform's calls under it run no code of the app's or
    /// the engine's, so the slot is whole.
    fn watching(&self) -> MutexGuard<'_, Option<Box<dyn Monitor>>> {
        self.watching.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl NetworkSource for PathSource {
    fn read(&self) -> Result<Connectivity, PluginError> {
        // Holds the first path only; a later one finds it full, or its receiver gone.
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
        // `on_change` itself stays here until the lock is free: with no monitor made, `watch`
        // drops only this copy of it under the lock, not what the engine put in it.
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
