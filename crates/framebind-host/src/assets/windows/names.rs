//! What the Windows half refuses, decided on the text alone.

use framebind_core::image::ImageError;

use crate::files::windows::names::is_refused_part;

/// Checks the asset's `path`, whose parts are split by `/`.
///
/// # Errors
///
/// [`ImageError::Malformed`] for a `\`, which is a part of a name on the other systems, and for a
/// `:`; [`ImageError::NotFound`] for a part that Windows would read as something else than the
/// file of that name.
pub(super) fn check_asked(path: &str) -> Result<(), ImageError> {
    if path.contains(['\\', ':']) {
        return Err(ImageError::Malformed);
    }
    if path.split('/').any(is_refused_part) {
        return Err(ImageError::NotFound);
    }
    Ok(())
}

/// Checks where the asset `path` below `root` led: `resolved` is the name the disk has for the
/// file, with every link followed.
///
/// # Errors
///
/// [`ImageError::Io`] when it is not below `root`; [`ImageError::NotFound`] when it is another
/// name than the one asked for: in another case, or a short name's long one.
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
