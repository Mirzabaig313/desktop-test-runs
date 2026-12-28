use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_demo::CHANNEL;
use framebind_plugin_demo::platform::DemoEngine;

use crate::source::{System, SystemSource};

/// The demo plugin's platform half on Windows and Linux. An app registers it in its `app!` line
/// with `AppConfig::platform_half`. The crate docs say what each call answers.
///
/// On other systems every call is answered as with no half (`PluginError::Missing`).
pub struct DemoHalf {
    /// `None` on a system this crate does not support.
    engine: Option<DemoEngine<SystemSource>>,
}

impl DemoHalf {
    /// Creates the half. It starts nothing until the first call or listener.
    ///
    /// `app_version` is what `device_info` answers for the app, usually
    /// `env!("CARGO_PKG_VERSION")`: no desktop system keeps it.
    pub fn new(app_version: &str) -> DemoHalf {
        DemoHalf::with_system(this_system(), app_version)
    }

    pub(crate) fn with_system(system: Option<Box<dyn System>>, app_version: &str) -> DemoHalf {
        DemoHalf {
            engine: system
                .map(|system| DemoEngine::new(SystemSource::new(system, app_version.to_owned()))),
        }
    }
}

#[cfg(target_os = "linux")]
fn this_system() -> Option<Box<dyn System>> {
    Some(Box::new(crate::linux::LinuxSystem::new()))
}

#[cfg(target_os = "windows")]
fn this_system() -> Option<Box<dyn System>> {
    Some(Box::new(crate::windows_values::WindowsSystem(
        crate::registry::LocalMachine,
    )))
}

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
