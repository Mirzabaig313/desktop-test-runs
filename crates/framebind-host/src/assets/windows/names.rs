//! The name checks, on text alone.

use framebind_core::image::ImageError;

use crate::files::windows::names::is_refused_part;

/// Checks an asset's `path` before anything is opened.
///
/// # Errors
///
/// [`ImageError::Malformed`] for a `\` or a `:`, [`ImageError::NotFound`] for a part that Windows
/// would read as something else.
pub(super) fn check_asked(path: &str) -> Result<(), ImageError> {
    if path.contains(['\\', ':']) {
        return Err(ImageError::Malformed);
    }
    if path.split('/').any(is_refused_part) {
        return Err(ImageError::NotFound);
    }
    Ok(())
}

/// Checks that `resolved`, the disk's name of the file with links followed, is `path` below `root`.
///
/// # Errors
///
/// [`ImageError::Io`] when it is not below `root`, [`ImageError::NotFound`] when the name differs,
/// in its case or as a short name.
pub(super) fn check_resolved(root: &str, path: &str, resolved: &str) -> Result<(), ImageError> {
    let below = resolved
        .strip_prefix(root)
        .and_then(|below| below.strip_prefix('\\'))
        .ok_or(ImageError::Io)?;
    if below.split('\\').eq(path.split('/')) {
        Ok(())
    } else {
        Err(ImageError::NotFound)
    }
}
