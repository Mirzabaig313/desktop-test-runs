//! The Windows half: no link is followed, and a name has to be the file's own, in its case.
//!
//! The folder comes resolved, in its `\\?\` form, and a path is joined to that. Windows takes such
//! a path as it is written: it drops no dot or space and looks for no device in it. The names are
//! checked all the same (`names`, on plain strings, so every machine tests it).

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

/// Whether a program's assets `folder` may be followed to where it leads: not when it is a link or
/// a junction, or cannot be looked at. It is opened as itself, so a link to a share is not
/// followed to find out.
#[cfg(windows)]
pub(super) fn may_follow(folder: &Path) -> bool {
    std::fs::symlink_metadata(folder).is_ok_and(|folder| !folder.file_type().is_symlink())
}

/// The asset at `path` below `root`, when that is the name the disk has for it.
#[cfg(windows)]
pub(super) fn resolve_in(root: &str, path: &str) -> Result<Zeroizing<String>, ImageError> {
    names::check_asked(path)?;
    let joined = joined(root, '\\', path);
    refuse_links(&joined, root.len())?;
    let resolved = resolved(&joined)?;
    names::check_resolved(root, path, &resolved)?;
    Ok(resolved)
}

/// The bytes of the file at `resolved`, which [`resolve_in`] gave.
#[cfg(windows)]
pub(super) fn read_resolved(
    files: &HostFiles,
    resolved: &str,
    max_bytes: usize,
    cancel: &CancelToken,
) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    files.read_resolved(Path::new(resolved), max_bytes, cancel)
}

/// Refuses a link or a junction at any part of `path` below its first `root_len` bytes. Each part
/// is opened as itself, so a link to another machine is not followed to find out where it leads.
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
