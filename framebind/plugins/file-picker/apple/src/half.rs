use std::fmt;
use std::sync::Arc;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf, PluginError};
use framebind_plugin_file_picker::CHANNEL;
use framebind_plugin_file_picker::platform::FilePickerEngine;

use crate::source::{Screen, ScreenSource};

/// The file picker plugin's platform half on Apple systems, over the system's document picker
/// (iPhone and Mac Catalyst) or open panel (native Mac). An app registers it in its `app!` line
/// with `AppConfig::platform_half`, beside the Rust half `framebind_plugin_file_picker`.
///
/// One pick runs at a time, and another is answered `Busy`. A cancel and the host's close take the
/// picker off the screen. `Debug` shows whether a pick runs, never a file.
///
/// On other systems every call is answered as with no half (`PluginError::Missing`).
pub struct FilePickerHalf {
    /// `None` on a system this crate does not support.
    engine: Option<FilePickerEngine<ScreenSource>>,
}

impl FilePickerHalf {
    /// Creates the half. It shows nothing until the first pick.
    pub fn new() -> FilePickerHalf {
        FilePickerHalf::with_screen(system_screen())
    }

    pub(crate) fn with_screen(screen: Option<Arc<dyn Screen>>) -> FilePickerHalf {
        FilePickerHalf {
            engine: screen.map(|screen| FilePickerEngine::new(ScreenSource::new(screen))),
        }
    }
}

impl Default for FilePickerHalf {
    fn default() -> FilePickerHalf {
        FilePickerHalf::new()
    }
}

#[cfg(target_vendor = "apple")]
fn system_screen() -> Option<Arc<dyn Screen>> {
    Some(Arc::new(crate::picker::SystemScreen))
}

#[cfg(not(target_vendor = "apple"))]
fn system_screen() -> Option<Arc<dyn Screen>> {
    None
}

impl PlatformHalf for FilePickerHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    /// The engine's: one pick, and one more call that is answered `Busy`.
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

    fn close(&self) {
        if let Some(engine) = &self.engine {
            engine.close();
        }
    }
}

impl fmt::Debug for FilePickerHalf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilePickerHalf")
            .field("engine", &self.engine)
            .finish()
    }
}
