//! The file reader the phone hosts install ([`App::set_file_reader`]): it reads the file an
//! [`Image::from_file`] names, so that no file of another kind can block or flood the image
//! pool's thread.
//!
//! The path is the app's choice: the reader reads any regular file the process can read, and adds
//! no folder rule. What it refuses, in order:
//! - before the open, a path that holds a `..` component (it could climb into any folder), and a
//!   path that, as written, lies under `/proc/` or `/sys/` or is either folder: their files report
//!   a size unrelated to their content;
//! - a file it cannot open; the open never waits (`O_NONBLOCK`, so a FIFO with no writer does not
//!   block), never makes a terminal the process's (`O_NOCTTY`), and closes on `exec` (std's
//!   `O_CLOEXEC`);
//! - a file that is not regular. Android, Linux and the native Mac ask the open descriptor
//!   (`fstat`, through std's `File::metadata`): a FIFO, a socket, a device or a folder is
//!   refused. An iPhone and Mac Catalyst never call `fstat` (a required-reason API there; the
//!   iPhone build refuses a new caller of it): the size comes from a seek to the end, as for a
//!   mapped font, so a FIFO fails the seek, a character device reads a size of 0 and a folder
//!   fails the read. A block device of some size, which only root can open there, is read up
//!   to the cap;
//! - on Android, Linux and the native Mac, a file on the device of `/proc` or of `/sys` (their
//!   device ids read once by [`HostFiles::new`]), asked of the open descriptor, so a symbolic link
//!   into either folder is refused with no gap between the check and the open. A folder mounted
//!   below them with a device of its own (`/sys/kernel/debug`, a cgroup tree) is not caught by
//!   this; its files meet the size checks. An iPhone and Mac Catalyst have neither folder;
//! - a size of 0, which a regular file of `/proc` or a device reports;
//! - a size past the caller's cap, before any byte is read;
//! - a file whose size changed while it was read.
//!
//! The bytes go into a [`Zeroizing`] buffer of the file's size and one byte more, made once, so
//! no copy of them is left behind by a buffer that grew. The descriptor closes when the `File`
//! drops, on every path. No `unsafe`: every call is std's.
//!
//! [`App::set_file_reader`]: framebind_core::App::set_file_reader
//! [`Image::from_file`]: framebind_core::Image::from_file

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path};

use framebind_core::image::{FilePath, FileReader, ImageError};
use framebind_core::plugin::CancelToken;
use zeroize::Zeroizing;

cfg_select! {
    any(target_os = "macos", target_os = "ios") => {
        /// `O_NONBLOCK` in Apple's `<sys/fcntl.h>`.
        const O_NONBLOCK: i32 = 0x0004;
        /// `O_NOCTTY` in Apple's `<sys/fcntl.h>`.
        const O_NOCTTY: i32 = 0x2_0000;
    }
    _ => {
        /// `O_NONBLOCK` in Linux's `asm-generic/fcntl.h`, which aarch64 and x86_64 use.
        const O_NONBLOCK: i32 = 0o4000;
        /// `O_NOCTTY` in Linux's `asm-generic/fcntl.h`, which aarch64 and x86_64 use.
        const O_NOCTTY: i32 = 0o400;
    }
}

/// The folders whose files report a size unrelated to their content: refused by path.
const KERNEL_FOLDERS: [&str; 2] = ["/proc", "/sys"];

/// Reads the files [`Image::from_file`](framebind_core::Image::from_file) names: the
/// [`FileReader`] both phone hosts install. The module's doc lists what it refuses.
#[derive(Debug, Clone, Copy)]
pub struct HostFiles {
    /// The device ids of `/proc` and `/sys`, where each exists.
    kernel_devices: KernelDevices,
}

/// The device ids of `/proc` and `/sys`, where each exists.
type KernelDevices = [Option<u64>; 2];

/// No kernel folder's device.
#[cfg(test)]
const NO_KERNEL_DEVICES: KernelDevices = [None, None];

impl HostFiles {
    /// A reader. On the targets that ask the open descriptor (Android, Linux, the native Mac) it
    /// reads the device ids of `/proc` and `/sys` here, once, where each exists; an iPhone and
    /// Mac Catalyst read none.
    pub fn new() -> HostFiles {
        HostFiles {
            kernel_devices: kernel_devices(),
        }
    }

    /// A reader that takes `kernel_devices` for the devices of `/proc` and `/sys`.
    #[cfg(all(test, not(target_os = "ios")))]
    fn with_kernel_devices(kernel_devices: KernelDevices) -> HostFiles {
        HostFiles { kernel_devices }
    }
}

impl Default for HostFiles {
    fn default() -> HostFiles {
        HostFiles::new()
    }
}

impl FileReader for HostFiles {
    fn read(
        &self,
        path: &FilePath,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        let path = Path::new(path.as_str());
        if refused_path(path) {
            return Err(ImageError::Io);
        }
        not_cancelled(cancel)?;
        let mut file = open_without_waiting(path)?;
        let size = file_size(&mut file, &self.kernel_devices)?;
        if size == 0 {
            return Err(ImageError::Io);
        }
        let len = usize::try_from(size).map_err(|_| ImageError::TooLarge)?;
        if len > max_bytes {
            return Err(ImageError::TooLarge);
        }
        not_cancelled(cancel)?;
        read_exactly(&mut file, len, max_bytes, cancel)
    }
}

/// Whether `path` is refused as written, before the open: it holds a `..` component, which
/// could climb into any folder, or it lies in `/proc` or `/sys` or is one of them. No heap.
fn refused_path(path: &Path) -> bool {
    if path.components().any(|part| part == Component::ParentDir) {
        return true;
    }
    let mut components = path.components();
    if components.next() != Some(Component::RootDir) {
        return false;
    }
    let Some(Component::Normal(first)) = components.next() else {
        return false;
    };
    KERNEL_FOLDERS
        .iter()
        .any(|folder| Path::new(folder).file_name() == Some(first))
}

cfg_select! {
    target_os = "ios" => {
        /// None: an iPhone and Mac Catalyst make no `stat` call, and have no `/proc` or `/sys`.
        fn kernel_devices() -> KernelDevices {
            [None, None]
        }
    }
    _ => {
        /// The device ids of `/proc` and `/sys`, each `None` where the folder does not exist or
        /// cannot be read.
        fn kernel_devices() -> KernelDevices {
            use std::os::unix::fs::MetadataExt;
            KERNEL_FOLDERS.map(|folder| std::fs::metadata(folder).ok().map(|m| m.dev()))
        }
    }
}

/// `Cancelled` once `cancel` is.
fn not_cancelled(cancel: &CancelToken) -> Result<(), ImageError> {
    if cancel.is_cancelled() {
        Err(ImageError::Cancelled)
    } else {
        Ok(())
    }
}

/// The file at `path` opened for reading without waiting and without taking a terminal.
fn open_without_waiting(path: &Path) -> Result<File, ImageError> {
    OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOCTTY)
        .open(path)
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => ImageError::NotFound,
            _ => ImageError::Io,
        })
}

cfg_select! {
    target_os = "ios" => {
        /// The size of the open `file`, from a seek to its end (no `fstat` on iOS targets).
        fn file_size(file: &mut File, _kernel_devices: &KernelDevices) -> Result<u64, ImageError> {
            size_by_seek(file)
        }
    }
    _ => {
        /// The size of the open `file`, a regular file on no kernel folder's device, asked of its
        /// descriptor.
        fn file_size(file: &mut File, kernel_devices: &KernelDevices) -> Result<u64, ImageError> {
            size_by_metadata(file, kernel_devices)
        }
    }
}

/// The size of `file` from `fstat` on its descriptor; `Io` for anything but a regular file, and
/// for a file on the device of `/proc` or `/sys` (`kernel_devices`).
#[cfg(any(not(target_os = "ios"), test))]
fn size_by_metadata(file: &File, kernel_devices: &KernelDevices) -> Result<u64, ImageError> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata().map_err(|_| ImageError::Io)?;
    if !metadata.is_file() {
        return Err(ImageError::Io);
    }
    // The device of the very file opened: a symbolic link into `/proc` or `/sys` leads here.
    if kernel_devices.contains(&Some(metadata.dev())) {
        return Err(ImageError::Io);
    }
    Ok(metadata.len())
}

/// The size of `file` from a seek to its end, then back to its start; `Io` when either seek
/// fails (a FIFO or a socket cannot seek).
#[cfg(any(target_os = "ios", test))]
fn size_by_seek(file: &mut File) -> Result<u64, ImageError> {
    use std::io::{Seek, SeekFrom};
    let size = file.seek(SeekFrom::End(0)).map_err(|_| ImageError::Io)?;
    file.seek(SeekFrom::Start(0)).map_err(|_| ImageError::Io)?;
    Ok(size)
}

/// The `len` bytes of `source`, into one buffer of `len + 1` bytes: a source that holds more
/// than `len` grew after its size was read, and is refused `TooLarge` when that passes
/// `max_bytes`, `Io` otherwise; one that holds fewer shrank, `Io`. `cancel` is checked between
/// reads. Every buffer that is not returned is wiped as it drops.
fn read_exactly(
    source: &mut impl Read,
    len: usize,
    max_bytes: usize,
    cancel: &CancelToken,
) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let mut bytes = Zeroizing::new(vec![0; len + 1]);
    let mut filled = 0;
    while filled < bytes.len() {
        not_cancelled(cancel)?;
        match source.read(&mut bytes[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(ImageError::Io),
        }
    }
    if filled > len {
        return Err(if filled > max_bytes {
            ImageError::TooLarge
        } else {
            ImageError::Io
        });
    }
    if filled < len {
        return Err(ImageError::Io);
    }
    // Shortens the buffer, which keeps its block: the wipe on drop covers the spare byte too.
    bytes.truncate(len);
    Ok(bytes)
}

#[cfg(test)]
mod tests;
