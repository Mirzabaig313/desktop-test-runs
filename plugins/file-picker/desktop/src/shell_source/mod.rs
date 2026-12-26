//! The plugin's `PickerSource` on Windows, over the calls to the system as a [`Shell`]: what each
//! ending of the dialog answers, which path is opened, and what is read of the opened file. The
//! calls themselves are in `dialog`, which Windows alone builds; this builds in the tests of
//! every host.

use std::io::{self, Read};
use std::sync::Arc;

use framebind_core::plugin::PluginError;
use framebind_plugin_file_picker::platform::{
    ErrorCode, ItemReader, PickCancel, PickReply, PickedItem, PickerSource, Shown,
};
use zeroize::Zeroizing;

use crate::filter::{Classes, Filter};
use crate::wide_path::WidePath;

/// The dialog's code when the user closed it: `HRESULT_FROM_WIN32(ERROR_CANCELLED)`.
pub(crate) const CLOSED_BY_USER: i32 = 0x8007_04c7_u32.cast_signed();
/// `REGDB_E_CLASSNOTREG`: this Windows has no file dialog.
pub(crate) const NO_DIALOG: i32 = 0x8004_0154_u32.cast_signed();

/// What the source asks of Windows.
pub(crate) trait Shell: Classes + Send + Sync + 'static {
    /// Shows the dialog offering `filter`, `None` for every file, and waits on the calling thread
    /// until the user closed it. The shell's path of the chosen file, without a NUL.
    ///
    /// A `cancel` that comes before the dialog shows keeps it from showing, as
    /// [`CLOSED_BY_USER`]. One that comes later leaves it to the user.
    ///
    /// # Errors
    ///
    /// The `HRESULT` of the call that failed.
    fn choose(
        &self,
        filter: Option<&Filter>,
        cancel: &PickCancel,
    ) -> Result<Zeroizing<Vec<u16>>, i32>;

    /// Opens the file at `path` to read it, and looks at what was opened.
    fn open(&self, path: &WidePath) -> io::Result<OpenedFile>;
}

/// A file that is open, and what its handle says of it.
pub(crate) struct OpenedFile {
    /// Whether it is a file on a disk or a share: no folder, pipe, console or other device.
    pub(crate) is_regular: bool,
    pub(crate) size: u64,
    pub(crate) bytes: Box<dyn Read>,
}

/// The file dialog over `S`. It holds nothing between two picks.
pub(crate) struct ShellSource<S> {
    shell: Arc<S>,
}

impl<S: Shell> ShellSource<S> {
    pub(crate) fn new(shell: S) -> ShellSource<S> {
        ShellSource {
            shell: Arc::new(shell),
        }
    }
}

impl<S: Shell> PickerSource for ShellSource<S> {
    fn show(&self, types: &[&str], cancel: &PickCancel) -> Result<Shown, PluginError> {
        let filter = Filter::of(types, &*self.shell);
        let chosen = match self.shell.choose(filter.as_ref(), cancel) {
            Ok(chosen) => chosen,
            Err(CLOSED_BY_USER) => return Ok(Shown::Closed),
            Err(NO_DIALOG) => return Err(PluginError::Missing),
            Err(_) => return Err(ErrorCode::Unreadable.into()),
        };
        let path = WidePath::from_shell(&chosen).ok_or(ErrorCode::Unreadable)?;
        Ok(Shown::Picked(Box::new(ShellItem {
            path,
            shell: Arc::clone(&self.shell),
        })))
    }
}

/// The file the user picked, by its path.
struct ShellItem<S> {
    path: WidePath,
    shell: Arc<S>,
}

impl<S: Shell> PickedItem for ShellItem<S> {
    fn read(self: Box<Self>, reader: &ItemReader<'_>) -> Result<PickReply, PluginError> {
        let mut file = self
            .shell
            .open(&self.path)
            .map_err(|_| ErrorCode::Unreadable)?;
        if !file.is_regular {
            return Err(ErrorCode::Unreadable.into());
        }
        let extension = self.path.extension();
        let mime_type = extension.and_then(|extension| self.shell.type_of(extension));
        reader.read(
            &self.path.display_name(),
            mime_type.as_ref().map(|each| each.as_str()),
            Some(file.size),
            &mut file.bytes,
        )
    }
}

#[cfg(test)]
mod tests;
