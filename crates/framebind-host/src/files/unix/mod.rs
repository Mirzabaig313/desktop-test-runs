//! The Unix half of the file reader: what is refused before the open, an open that never waits,
//! and the size of a regular file. The parent module's doc lists the refusals.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path};

use framebind_core::image::ImageError;

use super::open_error;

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

/// The device ids of `/proc` and `/sys`, where each exists.
type KernelDevices = [Option<u64>; 2];

/// No kernel folder's device.
#[cfg(test)]
const NO_KERNEL_DEVICES: KernelDevices = [None, None];

/// Opens files for [`HostFiles`](super::HostFiles).
#[derive(Debug, Clone, Copy)]
pub(super) struct Opener {
    /// The device ids of `/proc` and `/sys`, where each exists.
    kernel_devices: KernelDevices,
}

impl Opener {
    /// Reads the device ids of `/proc` and `/sys`, where each exists; an iPhone and Mac Catalyst
    /// read none.
    pub(super) fn new() -> Opener {
        Opener {
            kernel_devices: kernel_devices(),
        }
    }

    /// The file at `path`, opened without waiting, and its size.
    pub(super) fn open(&self, path: &Path) -> Result<(File, u64), ImageError> {
        let mut file = open_without_waiting(path)?;
        let size = file_size(&mut file, &self.kernel_devices)?;
        Ok((file, size))
    }
}

/// Whether `path` is refused as written, before the open: it holds a `..` component, which
/// could climb into any folder, it does not start at the root (a Windows drive path, which
/// `FilePath` takes, is a name below the working folder here), or it lies in `/proc` or `/sys` or
/// is one of them. No heap.
pub(super) fn is_refused_path(path: &str) -> bool {
    let path = Path::new(path);
    if path.components().any(|part| part == Component::ParentDir) {
        return true;
    }
    let mut components = path.components();
    if components.next() != Some(Component::RootDir) {
        return true;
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

/// The file at `path` opened for reading without waiting and without taking a terminal.
fn open_without_waiting(path: &Path) -> Result<File, ImageError> {
    OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOCTTY)
        .open(path)
        .map_err(|error| open_error(&error))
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
    #[cfg(any(target_os = "linux", target_os = "android"))]
    if is_opened_in_a_kernel_folder(file) {
        return Err(ImageError::Io);
    }
    Ok(metadata.len())
}

/// Whether the open `file` lies below `/proc` or `/sys`, by the path the kernel keeps for its
/// descriptor. It finds what the device id misses: a part of either folder that is mounted on its
/// own, as containers do it. False where that path cannot be read.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn is_opened_in_a_kernel_folder(file: &File) -> bool {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
        .is_ok_and(|real| KERNEL_FOLDERS.iter().any(|folder| real.starts_with(folder)))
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

#[cfg(test)]
mod tests;
