//! The refused names (`names`, tested on every system), and the open of a regular file.

pub(crate) mod names;

#[cfg(windows)]
use std::fs::File;
#[cfg(windows)]
use std::path::Path;

#[cfg(windows)]
use framebind_core::image::ImageError;

#[cfg(windows)]
pub(super) use names::is_refused_path;

#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
pub(super) struct Opener;

#[cfg(windows)]
impl Opener {
    pub(super) fn new() -> Opener {
        Opener
    }

    /// Opens a regular file and reads its size from the handle. A folder does not open this way.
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
