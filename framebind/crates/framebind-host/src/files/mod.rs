//! The file reader the hosts install ([`App::set_file_reader`]): it reads the file an
//! [`Image::from_file`] names, so that no file of another kind can block or flood the image
//! pool's thread, and on Windows no name can reach another machine.
//!
//! The path is the app's choice: the reader reads any regular file the process can read, and adds
//! no folder rule.
//!
//! # On Unix systems (`unix`)
//!
//! What it refuses, in order:
//! - before the open, a path that holds a `..` component (it could climb into any folder), one
//!   that does not start with `/` (a Windows drive path), and a path that, as written, lies under
//!   `/proc/` or `/sys/` or is either folder: their files report a size unrelated to their
//!   content;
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
//!   below them with a device of its own (`/sys/kernel/debug`, a cgroup tree, parts of `/proc` in
//!   a container) is caught by the path the kernel keeps for the descriptor (Android and Linux).
//!   An iPhone and Mac Catalyst have neither folder;
//! - then what both halves refuse, below.
//!
//! # On Windows (`windows`)
//!
//! - before the open, every path but a plain one on a drive (`C:\x`, `C:/x`). Refused are a
//!   network share, `\\?\` and `\\.\` paths and a path from the root of the current drive (its
//!   working folder may be on a share): opening a share makes Windows sign in to that machine, so
//!   a name from outside could send the user's sign-in proof to a stranger. Refused too are a
//!   second `:` (an NTFS stream), a part that names a device (`NUL.txt`) or ends in a dot or a
//!   space (`..` among them), and a character no file name holds;
//! - a file it cannot open, and one that is not regular, asked of the open file.
//!
//! A drive letter the user joined to a share is a drive here, and a link on the disk is followed,
//! also one that points to a share: both were set up on this machine, not by the name.
//!
//! # On both
//!
//! - a size of 0, which a regular file of `/proc` or a device reports;
//! - a size past the caller's cap, before any byte is read;
//! - a file whose size changed while it was read.
//!
//! The bytes go into a [`Zeroizing`] buffer of the file's size and one byte more, made once, so
//! no copy of them is left behind by a buffer that grew. The file closes when the `File` drops,
//! on every path. No `unsafe`: every call is std's.
//!
//! [`App::set_file_reader`]: framebind_core::App::set_file_reader
//! [`Image::from_file`]: framebind_core::Image::from_file

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use framebind_core::image::{FilePath, FileReader, ImageError};
use framebind_core::plugin::CancelToken;
use zeroize::Zeroizing;

#[cfg(unix)]
mod unix;
#[cfg(any(windows, test))]
pub(crate) mod windows;

#[cfg(unix)]
use self::unix as system;
#[cfg(windows)]
use self::windows as system;

/// Reads the files [`Image::from_file`](framebind_core::Image::from_file) names: the
/// [`FileReader`] of every host. The module's doc lists what it refuses.
#[derive(Debug, Clone, Copy)]
pub struct HostFiles {
    opener: system::Opener,
}

impl HostFiles {
    /// A reader. On the targets that ask the open descriptor (Android, Linux, the native Mac) it
    /// reads the device ids of `/proc` and `/sys` here, once, where each exists; an iPhone, Mac
    /// Catalyst and Windows read none.
    pub fn new() -> HostFiles {
        HostFiles {
            opener: system::Opener::new(),
        }
    }

    /// The bytes of the file at `path`, which the caller already resolved and checked: no check of
    /// the name is made.
    #[cfg(windows)]
    pub(crate) fn read_resolved(
        &self,
        path: &Path,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        read_opened(|| self.opener.open(path), max_bytes, cancel)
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
        let open = |path: &Path| self.opener.open(path);
        read_named(
            path.as_str(),
            system::is_refused_path,
            open,
            max_bytes,
            cancel,
        )
    }
}

/// The bytes of the file `path` names, opened with `open` unless `is_refused` refuses the name:
/// then nothing is opened.
fn read_named(
    path: &str,
    is_refused: fn(&str) -> bool,
    open: impl FnOnce(&Path) -> Result<(File, u64), ImageError>,
    max_bytes: usize,
    cancel: &CancelToken,
) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    if is_refused(path) {
        return Err(ImageError::Io);
    }
    read_opened(|| open(Path::new(path)), max_bytes, cancel)
}

/// The bytes of the file that `open` opens and gives the size of, at most `max_bytes` of them.
fn read_opened(
    open: impl FnOnce() -> Result<(File, u64), ImageError>,
    max_bytes: usize,
    cancel: &CancelToken,
) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    not_cancelled(cancel)?;
    let (mut file, size) = open()?;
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

/// `Cancelled` once `cancel` is.
fn not_cancelled(cancel: &CancelToken) -> Result<(), ImageError> {
    if cancel.is_cancelled() {
        Err(ImageError::Cancelled)
    } else {
        Ok(())
    }
}

/// What a failed open answers.
fn open_error(error: &io::Error) -> ImageError {
    match error.kind() {
        io::ErrorKind::NotFound => ImageError::NotFound,
        _ => ImageError::Io,
    }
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
pub(crate) mod tests;
