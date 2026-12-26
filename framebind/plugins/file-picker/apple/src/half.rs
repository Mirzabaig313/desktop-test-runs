//! The file picker plugin's platform half: a [`PlatformHalf`] on the plugin's own channel, over
//! the shared engine and the system's picker.

use std::fmt;
use std::sync::Arc;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf, PluginError};
use framebind_plugin_file_picker::CHANNEL;
use framebind_plugin_file_picker::platform::FilePickerEngine;

use crate::source::{Screen, ScreenSource};

/// The file picker plugin's platform half on Apple systems, over the system's document picker (an
/// iPhone and Mac Catalyst) or open panel (a native Mac); the twin of the Kotlin class
/// `FilePickerPlugin`. An app registers it in its `app!` line with `AppConfig::platform_half`,
/// beside the Rust half `framebind_plugin_file_picker`.
///
/// Its channel is `framebind_plugin_file_picker::CHANNEL` itself, so its name, its flag and its
/// limit cannot drift from the Rust half's. One pick runs at a time and holds a
/// `framebind-plugin` thread until the user is done; another is answered `Busy`. Everything of
/// UIKit's and AppKit's runs on the main thread. A cancel and the host's close take the picker
/// off the screen. `Debug` shows whether a pick runs, never a file.
///
/// Off Apple systems the half has no picker, and every call is answered as with no half
/// (`PluginError::Missing`).
pub struct FilePickerHalf {
    /// `None` where this crate has no picker.
    engine: Option<FilePickerEngine<ScreenSource>>,
}

impl FilePickerHalf {
    /// A half over the system's picker. It shows nothing until the first pick.
    pub fn new() -> FilePickerHalf {
        FilePickerHalf::with_screen(system_screen())
    }

    /// A half over `screen`; with `None` it answers every call `Missing`.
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

/// The system's picker.
#[cfg(target_vendor = "apple")]
fn system_screen() -> Option<Arc<dyn Screen>> {
    Some(Arc::new(crate::picker::SystemScreen))
}

/// None: this crate has a picker for Apple systems only.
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
