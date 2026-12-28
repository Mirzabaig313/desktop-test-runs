//! The refusals before the open, an open that never waits, and the size of a regular file.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path};

use framebind_core::image::ImageError;

use super::open_error;

cfg_select! {
    any(target_os = "macos", target_os = "ios") => {
        /// Apple's `<sys/fcntl.h>`.
        const O_NONBLOCK: i32 = 0x0004;
        /// Apple's `<sys/fcntl.h>`.
        const O_NOCTTY: i32 = 0x2_0000;
    }
    _ => {
        /// Linux's `asm-generic/fcntl.h`.
        const O_NONBLOCK: i32 = 0o4000;
        /// Linux's `asm-generic/fcntl.h`.
        const O_NOCTTY: i32 = 0o400;
    }
}

/// Files here report a size unrelated to their content.
const KERNEL_FOLDERS: [&str; 2] = ["/proc", "/sys"];

/// Of `/proc` and `/sys`, where they exist.
type KernelDevices = [Option<u64>; 2];

#[cfg(test)]
const NO_KERNEL_DEVICES: KernelDevices = [None, None];

#[derive(Debug, Clone, Copy)]
pub(super) struct Opener {
    kernel_devices: KernelDevices,
}

impl Opener {
    pub(super) fn new() -> Opener {
        Opener {
            kernel_devices: kernel_devices(),
        }
    }

    pub(super) fn open(&self, path: &Path) -> Result<(File, u64), ImageError> {
        let mut file = open_without_waiting(path)?;
        let size = file_size(&mut file, &self.kernel_devices)?;
        Ok((file, size))
    }
}

/// Refuses a path with a `..` part, a path that is not absolute (`FilePath` also takes Windows
/// drive paths), and one in `/proc` or `/sys`. Does not allocate.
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
        /// iOS has no `/proc` or `/sys`, and `stat` is a required-reason API there.
        fn kernel_devices() -> KernelDevices {
            [None, None]
        }
    }
    _ => {
        /// `None` where the folder does not exist.
        fn kernel_devices() -> KernelDevices {
            use std::os::unix::fs::MetadataExt;
            KERNEL_FOLDERS.map(|folder| std::fs::metadata(folder).ok().map(|m| m.dev()))
        }
    }
}

fn open_without_waiting(path: &Path) -> Result<File, ImageError> {
    OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOCTTY)
        .open(path)
        .map_err(|error| open_error(&error))
}

cfg_select! {
    target_os = "ios" => {
        /// `fstat` is a required-reason API on iOS.
        fn file_size(file: &mut File, _kernel_devices: &KernelDevices) -> Result<u64, ImageError> {
            size_by_seek(file)
        }
    }
    _ => {
        fn file_size(file: &mut File, kernel_devices: &KernelDevices) -> Result<u64, ImageError> {
            size_by_metadata(file, kernel_devices)
        }
    }
}

/// The size from `fstat`. `Io` if the file is not regular or lies in `/proc` or `/sys`.
#[cfg(any(not(target_os = "ios"), test))]
fn size_by_metadata(file: &File, kernel_devices: &KernelDevices) -> Result<u64, ImageError> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata().map_err(|_| ImageError::Io)?;
    if !metadata.is_file() {
        return Err(ImageError::Io);
    }
    // Of the open file, so a symbolic link into `/proc` or `/sys` is found too.
    if kernel_devices.contains(&Some(metadata.dev())) {
        return Err(ImageError::Io);
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    if is_opened_in_a_kernel_folder(file) {
        return Err(ImageError::Io);
    }
    Ok(metadata.len())
}

/// Whether the file's real path is below `/proc` or `/sys`. This finds parts that are mounted
/// separately, as containers do, and so have another device.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn is_opened_in_a_kernel_folder(file: &File) -> bool {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
        .is_ok_and(|real| KERNEL_FOLDERS.iter().any(|folder| real.starts_with(folder)))
}

/// The size from a seek to the end. `Io` for a pipe or a socket, which cannot seek.
#[cfg(any(target_os = "ios", test))]
fn size_by_seek(file: &mut File) -> Result<u64, ImageError> {
    use std::io::{Seek, SeekFrom};
    let size = file.seek(SeekFrom::End(0)).map_err(|_| ImageError::Io)?;
    file.seek(SeekFrom::Start(0)).map_err(|_| ImageError::Io)?;
    Ok(size)
}

#[cfg(test)]
mod tests;
