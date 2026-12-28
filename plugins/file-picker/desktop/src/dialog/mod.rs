//! The calls to Windows behind the picker: the common item dialog (`IFileOpenDialog`), the window
//! it is shown over, the registry's file types, and the chosen file's handle.
//!
//! A pick runs on one thread from start to end. `chooser` makes that thread a single-threaded COM
//! apartment, shows the dialog, copies the path out, and releases every COM object and the
//! apartment before it returns. The read uses no COM. Nothing here is called from another thread,
//! so a cancel cannot close the dialog.

use std::io;

use framebind_plugin_file_picker::platform::PickCancel;
use zeroize::Zeroizing;

use crate::filter::{ClassKey, Classes, Filter};
use crate::shell_source::{OpenedFile, Shell, ShellSource};
use crate::wide_path::WidePath;

mod apartment;
mod chooser;
mod file;
mod owner;
mod registry;

pub(crate) type DialogSource = ShellSource<WindowsShell>;

pub(crate) struct WindowsShell;

impl Classes for WindowsShell {
    fn key_at(&self, index: u32) -> ClassKey {
        registry::class_key_at(index)
    }

    fn type_of(&self, extension: &[u16]) -> Option<Zeroizing<String>> {
        registry::type_of(extension)
    }

    fn extension_of(&self, mime_type: &str) -> Option<Vec<u16>> {
        registry::extension_of(mime_type)
    }
}

impl Shell for WindowsShell {
    fn choose(
        &self,
        filter: Option<&Filter>,
        cancel: &PickCancel,
    ) -> Result<Zeroizing<Vec<u16>>, i32> {
        chooser::choose(filter, &|| !cancel.is_cancelled())
    }

    fn open(&self, path: &WidePath) -> io::Result<OpenedFile> {
        file::open(path)
    }
}

#[cfg(test)]
mod tests;
