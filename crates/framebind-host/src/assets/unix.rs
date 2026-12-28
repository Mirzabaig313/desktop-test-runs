//! Links that stay in the folder are followed.

use std::path::Path;

use framebind_core::image::{FilePath, FileReader, ImageError};
use framebind_core::plugin::CancelToken;
use zeroize::Zeroizing;

use super::{joined, resolved};
use crate::files::HostFiles;
use crate::mapped_file::under_folders;

/// Always true: no link here can sign in to another machine.
pub(super) fn may_follow(_folder: &Path) -> bool {
    true
}

/// Resolves the asset at `path`. Refused if it is not below `root`.
pub(super) fn resolve_in(root: &str, path: &str) -> Result<Zeroizing<String>, ImageError> {
    let joined = joined(root, '/', path);
    // As written, before any link is followed.
    if !under_folders(Path::new(joined.as_str()), &[root]) {
        return Err(ImageError::Malformed);
    }
    let resolved = resolved(&joined)?;
    // Again with links resolved, to refuse a link out of the folder.
    if !under_folders(Path::new(resolved.as_str()), &[root]) {
        return Err(ImageError::Io);
    }
    Ok(resolved)
}

/// Reads the file at `resolved`, a result of [`resolve_in`].
pub(super) fn read_resolved(
    files: &HostFiles,
    resolved: &str,
    max_bytes: usize,
    cancel: &CancelToken,
) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let file = FilePath::new(resolved).map_err(|_| ImageError::Io)?;
    files.read(&file, max_bytes, cancel)
}
