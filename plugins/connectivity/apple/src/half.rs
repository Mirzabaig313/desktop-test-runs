//! The connectivity plugin's platform half: a [`PlatformHalf`] on the plugin's own channel, over
//! the shared engine and the platform's path monitors.

use std::fmt;
use std::time::Duration;

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_connectivity::CHANNEL;
use framebind_plugin_connectivity::platform::ConnectivityEngine;

use crate::source::{MAX_FIRST_PATH_WAIT_MS, PathSource, Paths};

/// The connectivity plugin's platform half on Apple systems, over Network framework's path
/// monitor; the twin of the Kotlin class `ConnectivityPlugin`. An app registers it in its `app!`
/// line with `AppConfig::platform_half`, beside the Rust half `framebind_plugin_connectivity`.
///
/// Its channel is `framebind_plugin_connectivity::CHANNEL` itself, so its name, its flag and its
/// limit cannot drift from the Rust half's. It runs one call at a time. While the app listens it
/// keeps one monitor and answers a call with that monitor's last path; otherwise a call starts a
/// monitor of its own and waits at most 2,000 ms for the first path. The crate docs say what
/// each value means here. `Debug` shows whether it watches, never the network's state.
///
/// Off Apple systems the half has no monitor, and every call is answered as with no half
/// (`PluginError::Missing`).
pub struct ConnectivityHalf {
    /// `None` where the platform has no path monitor.
    engine: Option<ConnectivityEngine<PathSource>>,
}

impl ConnectivityHalf {
    /// A half over the system's path monitor. It starts nothing until the first call or listener.
    pub fn new() -> ConnectivityHalf {
        ConnectivityHalf::with_paths(
            system_paths(),
            Duration::from_millis(MAX_FIRST_PATH_WAIT_MS),
        )
    }

    /// A half over `paths`, whose reads wait at most `first_path_wait` for a first path; with
    /// `None` it answers every call `Missing`.
    pub(crate) fn with_paths(
        paths: Option<Box<dyn Paths>>,
        first_path_wait: Duration,
    ) -> ConnectivityHalf {
        ConnectivityHalf {
            engine: paths
                .map(|paths| ConnectivityEngine::new(PathSource::new(paths, first_path_wait))),
        }
    }
}

impl Default for ConnectivityHalf {
    fn default() -> ConnectivityHalf {
        ConnectivityHalf::new()
    }
}

/// Network framework's path monitors.
#[cfg(target_vendor = "apple")]
fn system_paths() -> Option<Box<dyn Paths>> {
    Some(Box::new(crate::path::SystemPaths::new()))
}

/// None: this crate has a source for Apple systems only.
#[cfg(not(target_vendor = "apple"))]
fn system_paths() -> Option<Box<dyn Paths>> {
    None
}

impl PlatformHalf for ConnectivityHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    /// One call at a time: a read's monitor is the only one beside the watch's.
    fn concurrency(&self) -> usize {
        1
    }

    fn call(&self, call: HalfCall) {
        match &self.engine {
            Some(engine) => engine.call(call),
            None => call.reply(Err(PluginError::Missing)),
        }
    }

    fn listen(&self, events: HalfEvents) {
        if let Some(engine) = &self.engine {
            engine.listen(events);
        }
    }

    fn unlisten(&self) {
        if let Some(engine) = &self.engine {
            engine.unlisten();
        }
    }

    fn close(&self) {
        if let Some(engine) = &self.engine {
            engine.close();
        }
    }
}

impl fmt::Debug for ConnectivityHalf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectivityHalf")
            .field("engine", &self.engine)
            .finish()
    }
}
