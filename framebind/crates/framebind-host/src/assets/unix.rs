//! The Unix half: a link that stays in the folder is followed.

use std::path::Path;

use framebind_core::image::{FilePath, FileReader, ImageError};
use framebind_core::plugin::CancelToken;
use zeroize::Zeroizing;

use super::{joined, resolved};
use crate::files::HostFiles;
use crate::mapped_file::under_folders;

/// Whether a program's assets `folder` may be followed to where it leads: always, as no link
/// here can sign in to another machine.
pub(super) fn may_follow(_folder: &Path) -> bool {
    true
}

/// The asset at `path` below `root` with its links resolved, when it lies there.
pub(super) fn resolve_in(root: &str, path: &str) -> Result<Zeroizing<String>, ImageError> {
    let joined = joined(root, '/', path);
    // The path as written: no link is followed yet.
    if !under_folders(Path::new(joined.as_str()), &[root]) {
        return Err(ImageError::Malformed);
    }
    let resolved = resolved(&joined)?;
    // The path with its links resolved: a link out of the folder is refused here.
    if !under_folders(Path::new(resolved.as_str()), &[root]) {
        return Err(ImageError::Io);
    }
    Ok(resolved)
}

/// The bytes of the file at `resolved`, which [`resolve_in`] gave.
pub(super) fn read_resolved(
    files: &HostFiles,
    resolved: &str,
    max_bytes: usize,
    cancel: &CancelToken,
) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let file = FilePath::new(resolved).map_err(|_| ImageError::Io)?;
    files.read(&file, max_bytes, cancel)
}
