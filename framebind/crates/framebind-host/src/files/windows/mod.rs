//! The Windows half of the file reader: which names are refused before any open (`names`, on plain
//! strings, so every machine tests it), and the open of a regular file, with std's calls alone.

pub(crate) mod names;

#[cfg(windows)]
use std::fs::File;
#[cfg(windows)]
use std::path::Path;

#[cfg(windows)]
use framebind_core::image::ImageError;

#[cfg(windows)]
pub(super) use names::is_refused_path;

/// Opens files for [`HostFiles`](super::HostFiles).
#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
pub(super) struct Opener;

#[cfg(windows)]
impl Opener {
    pub(super) fn new() -> Opener {
        Opener
    }

    /// The regular file at `path` and its size, both asked of the open file. A folder does not
    /// open here, and what is no file (a pipe, a device) answers no size.
    pub(super) fn open(self, path: &Path) -> Result<(File, u64), ImageError> {
        let file = File::open(path).map_err(|error| super::open_error(&error))?;
        let metadata = file.metadata().map_err(|_| ImageError::Io)?;
        if !metadata.is_file() {
            return Err(ImageError::Io);
        }
        Ok((file, metadata.len()))
    }
}

#[cfg(test)]
mod tests;
