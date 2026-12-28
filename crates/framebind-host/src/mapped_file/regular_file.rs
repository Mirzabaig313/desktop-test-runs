//! Opens a font file without waiting, and only if it is a regular file.
//!
//! A path can be swapped for a pipe between a check and the open. So the open itself does not wait
//! (`O_NONBLOCK`), and the kind of file is read from the open descriptor.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

cfg_select! {
    any(
        target_os = "android",
        target_os = "linux",
        target_os = "macos",
        target_os = "ios"
    ) => {
        cfg_select! {
            any(target_os = "macos", target_os = "ios") => {
                /// Apple's `<sys/fcntl.h>`.
                const O_NONBLOCK: i32 = 0x0004;
                /// Apple's `<sys/fcntl.h>`. The open fails if the last component is a symbolic
                /// link.
                pub(super) const O_NOFOLLOW: i32 = 0x0100;
            }
            _ => {
                /// Linux's `asm-generic/fcntl.h`.
                const O_NONBLOCK: i32 = 0o4000;
                /// Linux's `asm/fcntl.h` for ARM. The open fails if the last component is a
                /// symbolic link.
                #[cfg(target_arch = "aarch64")]
                pub(super) const O_NOFOLLOW: i32 = 0o100_000;
                /// Linux's `asm-generic/fcntl.h`. The open fails if the last component is a
                /// symbolic link.
                #[cfg(target_arch = "x86_64")]
                pub(super) const O_NOFOLLOW: i32 = 0o400_000;
                #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
                compile_error!("O_NOFOLLOW is declared for aarch64 and x86_64 only");
            }
        }

        /// Opens any kind of file for reading without waiting. `flags` is [`O_NOFOLLOW`], or 0 to
        /// follow links.
        pub(super) fn open_without_waiting(path: &Path, flags: i32) -> io::Result<File> {
            use std::os::unix::fs::OpenOptionsExt;

            OpenOptions::new()
                .read(true)
                .custom_flags(O_NONBLOCK | flags)
                .open(path)
        }
    }
    _ => {
        fn open_without_waiting(path: &Path, _flags: i32) -> io::Result<File> {
            OpenOptions::new().read(true).open(path)
        }
    }
}

/// Opens the regular file at `path`, following links. `None` for any other kind of file.
pub(super) fn open_regular(path: &Path) -> Option<File> {
    regular(open_without_waiting(path, 0))
}

/// [`open_regular`] for a resolved path: a symbolic link there is newer than the check, and is
/// refused.
#[cfg(any(target_os = "android", target_os = "linux", target_os = "macos"))]
pub(super) fn open_regular_no_follow(path: &Path) -> Option<File> {
    regular(open_without_waiting(path, O_NOFOLLOW))
}

fn regular(opened: io::Result<File>) -> Option<File> {
    let file = opened.ok()?;
    file.metadata().ok()?.is_file().then_some(file)
}
