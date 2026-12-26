//! The file picker plugin's platform half: a [`PlatformHalf`] on the plugin's own channel, over
//! the shared engine and this system's picker.

use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf, PluginError};
use framebind_plugin_file_picker::CHANNEL;
use framebind_plugin_file_picker::platform::FilePickerEngine;

#[cfg(target_os = "windows")]
use crate::dialog::DialogSource as Source;
#[cfg(target_os = "linux")]
use crate::portal::PortalSource as Source;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
use no_source::NoSource as Source;

/// The file picker plugin's platform half on desktop systems, over the desktop portal's file
/// dialog on Linux and the common item dialog on Windows; the twin of the Kotlin class
/// `FilePickerPlugin`. An app registers it in its `app!` line with `AppConfig::platform_half`,
/// beside the Rust half `framebind_plugin_file_picker`.
///
/// Its channel is `framebind_plugin_file_picker::CHANNEL` itself, so its name, its flag and its
/// limit cannot drift from the Rust half's. One pick runs at a time and holds a
/// `framebind-plugin` thread, and on Linux one connection to the session bus while the dialog
/// shows; another is answered `Busy`. On Linux a cancel and the host's close make that thread close
/// the dialog; on Windows the dialog stays until the user closes it or the program ends.
/// `Debug` shows whether a pick runs, never a file.
///
/// On other systems the half has no picker, and every call is answered as with no half
/// (`PluginError::Missing`).
pub struct FilePickerHalf {
    /// `None` where this crate has no picker.
    engine: Option<FilePickerEngine<Source>>,
}

impl FilePickerHalf {
    /// A half over the system's picker. It calls nothing and shows nothing until the first pick.
    pub fn new() -> FilePickerHalf {
        FilePickerHalf::with_source(system_source())
    }

    /// A half over `source`; with `None` it answers every call `Missing`.
    pub(crate) fn with_source(source: Option<Source>) -> FilePickerHalf {
        FilePickerHalf {
            engine: source.map(FilePickerEngine::new),
        }
    }
}

impl Default for FilePickerHalf {
    fn default() -> FilePickerHalf {
        FilePickerHalf::new()
    }
}

#[cfg(target_os = "windows")]
fn system_source() -> Option<Source> {
    Some(Source::new(crate::dialog::WindowsShell))
}

#[cfg(target_os = "linux")]
fn system_source() -> Option<Source> {
    Some(Source::new())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn system_source() -> Option<Source> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod no_source {
    use framebind_core::plugin::PluginError;
    use framebind_plugin_file_picker::platform::{PickCancel, PickerSource, Shown};

    /// The picker of a system this crate has none for: no value of it exists.
    pub(crate) enum NoSource {}

    impl PickerSource for NoSource {
        fn show(&self, _types: &[&str], _cancel: &PickCancel) -> Result<Shown, PluginError> {
            match *self {}
        }
    }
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
