use std::fmt;
use std::time::Duration;

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_connectivity::CHANNEL;
use framebind_plugin_connectivity::platform::ConnectivityEngine;

use crate::source::{MAX_FIRST_PATH_WAIT_MS, PathSource, Paths};

/// The connectivity plugin's platform half on Apple systems, over Network framework's path monitor.
/// An app registers it in its `app!` line with `AppConfig::platform_half`, beside the Rust half
/// `framebind_plugin_connectivity`.
///
/// While the app listens, the half keeps one monitor and answers a call with that monitor's last
/// path. Otherwise a call starts a monitor of its own and waits at most 2,000 ms for the first
/// path. `Debug` shows whether it watches, never the network's state.
///
/// On other systems every call is answered as with no half (`PluginError::Missing`).
pub struct ConnectivityHalf {
    /// `None` on a system this crate does not support.
    engine: Option<ConnectivityEngine<PathSource>>,
}

impl ConnectivityHalf {
    /// Creates the half. It starts nothing until the first call or listener.
    pub fn new() -> ConnectivityHalf {
        ConnectivityHalf::with_paths(
            system_paths(),
            Duration::from_millis(MAX_FIRST_PATH_WAIT_MS),
        )
    }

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

#[cfg(target_vendor = "apple")]
fn system_paths() -> Option<Box<dyn Paths>> {
    Some(Box::new(crate::path::SystemPaths::new()))
}

#[cfg(not(target_vendor = "apple"))]
fn system_paths() -> Option<Box<dyn Paths>> {
    None
}

impl PlatformHalf for ConnectivityHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    /// At most one read's monitor runs beside the watch's.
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
