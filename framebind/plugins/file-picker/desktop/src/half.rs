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

/// The file picker plugin's platform half on Linux and Windows, over the desktop portal's file
/// dialog and the common item dialog. An app registers it in its `app!` line with
/// `AppConfig::platform_half`, beside the Rust half `framebind_plugin_file_picker`.
///
/// One pick runs at a time, and another is answered `Busy`. On Linux a cancel and the host's close
/// close the dialog. On Windows the dialog stays until the user closes it or the program ends.
/// `Debug` shows whether a pick runs, never a file.
///
/// On other systems every call is answered as with no half (`PluginError::Missing`).
pub struct FilePickerHalf {
    /// `None` on a system this crate does not support.
    engine: Option<FilePickerEngine<Source>>,
}

impl FilePickerHalf {
    /// Creates the half. It calls nothing and shows nothing until the first pick.
    pub fn new() -> FilePickerHalf {
        FilePickerHalf::with_source(system_source())
    }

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

    /// Stands for the picker on a system this crate does not support. It has no value.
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
