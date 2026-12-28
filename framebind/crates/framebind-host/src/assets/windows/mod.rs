//! No link is followed, and a name has to match the file's own, including its case.
//!
//! The folder is resolved to its `\\?\` form. Windows takes such a path literally, so a trailing
//! dot or a device name has no special meaning, but `names` refuses them all the same.

mod names;

#[cfg(windows)]
use std::path::Path;

#[cfg(windows)]
use framebind_core::image::ImageError;
#[cfg(windows)]
use framebind_core::plugin::CancelToken;
#[cfg(windows)]
use zeroize::Zeroizing;

#[cfg(windows)]
use super::{joined, missing_or_io, resolved};
#[cfg(windows)]
use crate::files::HostFiles;

/// Whether `folder` is no link or junction. It is opened as itself, so a link to a share is not
/// followed.
#[cfg(windows)]
pub(super) fn may_follow(folder: &Path) -> bool {
    std::fs::symlink_metadata(folder).is_ok_and(|folder| !folder.file_type().is_symlink())
}

/// Resolves the asset at `path`. Refused if the disk has another name for it.
#[cfg(windows)]
pub(super) fn resolve_in(root: &str, path: &str) -> Result<Zeroizing<String>, ImageError> {
    names::check_asked(path)?;
    let joined = joined(root, '\\', path);
    refuse_links(&joined, root.len())?;
    let resolved = resolved(&joined)?;
    names::check_resolved(root, path, &resolved)?;
    Ok(resolved)
}

/// Reads the file at `resolved`, a result of [`resolve_in`].
#[cfg(windows)]
pub(super) fn read_resolved(
    files: &HostFiles,
    resolved: &str,
    max_bytes: usize,
    cancel: &CancelToken,
) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    files.read_resolved(Path::new(resolved), max_bytes, cancel)
}

/// Refuses a link or junction in any part of `path` after `root_len` bytes. Each part is opened as
/// itself, so none is followed.
#[cfg(windows)]
fn refuse_links(path: &str, root_len: usize) -> Result<(), ImageError> {
    let ends = path.match_indices('\\').map(|(at, _)| at);
    for end in ends.filter(|end| *end > root_len).chain([path.len()]) {
        let part = std::fs::symlink_metadata(&path[..end]).map_err(|e| missing_or_io(&e))?;
        if part.file_type().is_symlink() {
            return Err(ImageError::Io);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
