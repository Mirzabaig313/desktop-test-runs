//! The demo plugin's platform half: a [`PlatformHalf`] on the plugin's own channel, over the
//! shared engine and the system's values.

use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_demo::CHANNEL;
use framebind_plugin_demo::platform::DemoEngine;

use crate::source::{System, SystemSource};

/// The demo plugin's platform half on desktop systems; the twin of the Kotlin class `DemoPlugin`. An
/// app registers it in its `app!` line with `AppConfig::platform_half`, beside the Rust half
/// `framebind_plugin_demo`. The crate docs say what each call answers here. `Debug` shows whether
/// it ticks and how many slow calls wait.
///
/// On systems other than Windows and Linux the half has no system to ask, and every call is
/// answered as with no half (`PluginError::Missing`).
pub struct DemoHalf {
    /// `None` where this crate has no system to ask.
    engine: Option<DemoEngine<SystemSource>>,
}

impl DemoHalf {
    /// A half over the system. It asks and starts nothing until the first call or listener.
    ///
    /// `app_version` is what `device_info` answers for the app: no desktop system keeps it, so the
    /// app gives its own, as `env!("CARGO_PKG_VERSION")`.
    pub fn new(app_version: &str) -> DemoHalf {
        DemoHalf::with_system(this_system(), app_version)
    }

    /// A half over `system`; with `None` it answers every call `Missing`.
    pub(crate) fn with_system(system: Option<Box<dyn System>>, app_version: &str) -> DemoHalf {
        DemoHalf {
            engine: system
                .map(|system| DemoEngine::new(SystemSource::new(system, app_version.to_owned()))),
        }
    }
}

/// The system the app runs on.
#[cfg(target_os = "linux")]
fn this_system() -> Option<Box<dyn System>> {
    Some(Box::new(crate::linux::LinuxSystem::new()))
}

/// The system the app runs on.
#[cfg(target_os = "windows")]
fn this_system() -> Option<Box<dyn System>> {
    Some(Box::new(crate::windows_values::WindowsSystem(
        crate::registry::LocalMachine,
    )))
}

/// None: this crate asks Windows and Linux only.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn this_system() -> Option<Box<dyn System>> {
    None
}

impl PlatformHalf for DemoHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    fn concurrency(&self) -> usize {
        self.engine
            .as_ref()
            .map_or(1, |engine| engine.concurrency())
    }

    fn call(&self, call: HalfCall) {
        match &self.engine {
            Some(engine) => engine.call(call),
            None => call.reply(Err(PluginError::Missing)),
        }
    }

    fn cancel(&self, id: u64) {
        if let Some(engine) = &self.engine {
            engine.cancel(id);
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

impl fmt::Debug for DemoHalf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DemoHalf")
            .field("engine", &self.engine)
            .finish()
    }
}
