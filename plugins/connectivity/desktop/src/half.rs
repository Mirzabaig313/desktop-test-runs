//! The connectivity plugin's platform half: a [`PlatformHalf`] on the plugin's own channel, over
//! the shared engine and this system's source.

use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_connectivity::CHANNEL;
use framebind_plugin_connectivity::platform::ConnectivityEngine;

#[cfg(target_os = "windows")]
use crate::hint_source::HintSource as Source;
#[cfg(target_os = "linux")]
use crate::portal::PortalSource as Source;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
use no_source::NoSource as Source;

/// The connectivity plugin's platform half on Windows and Linux, over the network connectivity
/// hint and the desktop portal; the twin of the Kotlin class `ConnectivityPlugin`. An app
/// registers it in its `app!` line with `AppConfig::platform_half`, beside the Rust half
/// `framebind_plugin_connectivity`.
///
/// Its channel is `framebind_plugin_connectivity::CHANNEL` itself, so its name, its flag and its
/// limit cannot drift from the Rust half's. It runs one call at a time. While the app listens a
/// call answers the last report; otherwise it reads once, on Linux for at most 2,000 ms. The
/// crate docs say what each value means here, and when a call answers `PluginError::Missing`.
/// `Debug` shows whether it watches, never the network's state.
///
/// On other systems every call is answered as with no half (`PluginError::Missing`).
pub struct ConnectivityHalf {
    /// `None` where this crate has no source.
    engine: Option<ConnectivityEngine<Source>>,
}

impl ConnectivityHalf {
    /// A half over the system's own source. It asks the system nothing and starts nothing until
    /// the first call or listener.
    pub fn new() -> ConnectivityHalf {
        ConnectivityHalf::with_source(system_source())
    }

    /// A half over `source`; with `None` it answers every call `Missing`.
    pub(crate) fn with_source(source: Option<Source>) -> ConnectivityHalf {
        ConnectivityHalf {
            engine: source.map(ConnectivityEngine::new),
        }
    }
}

impl Default for ConnectivityHalf {
    fn default() -> ConnectivityHalf {
        ConnectivityHalf::new()
    }
}

#[cfg(target_os = "linux")]
fn system_source() -> Option<Source> {
    Some(Source::new())
}

#[cfg(target_os = "windows")]
fn system_source() -> Option<Source> {
    Some(Source::new(std::sync::Arc::new(
        crate::hint::SystemHints::new(),
    )))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn system_source() -> Option<Source> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod no_source {
    use framebind_core::plugin::PluginError;
    use framebind_plugin_connectivity::Connectivity;
    use framebind_plugin_connectivity::platform::{NetworkSource, OnChange};

    /// The source of a system this crate has none for: no value of it exists.
    pub(crate) enum NoSource {}

    impl NetworkSource for NoSource {
        fn read(&self) -> Result<Connectivity, PluginError> {
            match *self {}
        }

        fn start(&self, _on_change: OnChange) -> Result<(), PluginError> {
            match *self {}
        }

        fn stop(&self) {
            match *self {}
        }
    }
}

impl PlatformHalf for ConnectivityHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    /// One call at a time: at most one read runs beside the watch.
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
