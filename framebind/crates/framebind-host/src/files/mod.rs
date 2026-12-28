//! Reads the files that [`Image::from_file`] names. The path is the app's choice, and any regular
//! file the process can read is allowed.
//!
//! On every system it refuses a file that is not regular, one that reports a size of 0, one larger
//! than the caller's cap (before a byte is read), and one whose size changes during the read. The
//! bytes go into one [`Zeroizing`] buffer that never grows, so no copy is left behind.
//!
//! # Unix
//!
//! - A path with a `..` part, one that does not start with `/`, and one below `/proc` or `/sys` are
//!   refused before the open, since files there report sizes unrelated to their content.
//! - The open never waits for a pipe's writer and never takes a terminal.
//! - Links into `/proc` and `/sys` are found by the open file's device and, on Linux and Android,
//!   its real path.
//! - On iOS targets `fstat` is a required-reason API, so the size comes from a seek to the end.
//!   Pipes and folders still fail, but a block device would be read up to the cap.
//!
//! # Windows
//!
//! - Only plain paths on a drive (`C:\x`) are opened. Opening a network share makes Windows sign in
//!   to that machine, so a name from outside could send the user's credentials to a stranger.
//! - NTFS streams, device names, and parts that end in a dot or a space are refused.
//! - A drive letter mapped to a share, and a link on the disk that leads to one, are followed: the
//!   user set those up.
//!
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

/// The [`FileReader`] of every host. The module's doc lists what it refuses.
#[derive(Debug, Clone, Copy)]
pub struct HostFiles {
    opener: system::Opener,
}

impl HostFiles {
    /// Reads the device ids of `/proc` and `/sys`, where the system has them.
    pub fn new() -> HostFiles {
        HostFiles {
            opener: system::Opener::new(),
        }
    }

    /// Reads the file at `path`, which the caller has resolved and checked.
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

/// Reads the file at `path` with `open`, unless `is_refused` refuses the name.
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

fn not_cancelled(cancel: &CancelToken) -> Result<(), ImageError> {
    if cancel.is_cancelled() {
        Err(ImageError::Cancelled)
    } else {
        Ok(())
    }
}

fn open_error(error: &io::Error) -> ImageError {
    match error.kind() {
        io::ErrorKind::NotFound => ImageError::NotFound,
        _ => ImageError::Io,
    }
}

/// Reads exactly `len` bytes of `source`. The buffer has one byte more, to notice a file that grew:
/// that is `TooLarge` past `max_bytes` and `Io` otherwise. A file that shrank is `Io`.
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
    // `truncate` keeps the block, so the wipe on drop covers the spare byte too.
    bytes.truncate(len);
    Ok(bytes)
}

#[cfg(test)]
pub(crate) mod tests;
