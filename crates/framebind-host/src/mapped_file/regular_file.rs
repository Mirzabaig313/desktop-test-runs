//! Opening a font file: the open never waits, and only a regular file comes out of it.
//!
//! The path is not checked first: whatever is there can be swapped for a pipe before the open. The
//! open itself does not wait for a pipe's writer (`O_NONBLOCK`, which changes nothing for a
//! regular file), and the kind of file is read from the open descriptor, so it is the kind of the
//! very file that is read or mapped.
//!
//! The two flags are declared here for the targets [`super`] names, as `mmap` is; elsewhere no
//! file is mapped and the open is a plain one.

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
                /// `O_NONBLOCK` in Apple's `<sys/fcntl.h>`.
                const O_NONBLOCK: i32 = 0x0004;
                /// `O_NOFOLLOW` in Apple's `<sys/fcntl.h>`: the open fails when the last component
                /// is a symbolic link.
                pub(super) const O_NOFOLLOW: i32 = 0x0100;
            }
            _ => {
                /// `O_NONBLOCK` in Linux's `asm-generic/fcntl.h`, for both architectures below.
                const O_NONBLOCK: i32 = 0o4000;
                /// `O_NOFOLLOW`: the open fails when the last component is a symbolic link. Linux's
                /// `asm/fcntl.h` gives ARM a value of its own, and x86_64 takes the one of
                /// `asm-generic/fcntl.h`.
                #[cfg(target_arch = "aarch64")]
                pub(super) const O_NOFOLLOW: i32 = 0o100_000;
                /// `O_NOFOLLOW` in Linux's `asm-generic/fcntl.h`: the open fails when the last
                /// component is a symbolic link.
                #[cfg(target_arch = "x86_64")]
                pub(super) const O_NOFOLLOW: i32 = 0o400_000;
                #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
                compile_error!("O_NOFOLLOW is declared for aarch64 and x86_64 only");
            }
        }

        /// The file at `path` opened for reading without waiting, with `flags` ([`O_NOFOLLOW`], or
        /// 0 to follow links), whatever kind of file it is.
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

/// The regular file at `path`, opened for reading: `None` when it cannot be opened or is another
/// kind of file (a directory, a device, a pipe). Symbolic links are followed.
pub(super) fn open_regular(path: &Path) -> Option<File> {
    regular(open_without_waiting(path, 0))
}

/// [`open_regular`] for a path already resolved: a symbolic link there was put in place after that,
/// and gives `None`.
#[cfg(any(target_os = "android", target_os = "linux", target_os = "macos"))]
pub(super) fn open_regular_no_follow(path: &Path) -> Option<File> {
    regular(open_without_waiting(path, O_NOFOLLOW))
}

/// `opened` when it is a regular file, asked of the descriptor.
fn regular(opened: io::Result<File>) -> Option<File> {
    let file = opened.ok()?;
    file.metadata().ok()?.is_file().then_some(file)
}
