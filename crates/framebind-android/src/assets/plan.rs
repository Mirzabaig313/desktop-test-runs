//! The checks of an asset read and of `nativeSetAssets`, without platform calls.
//!
//! An asset's length and every count a read answers are hostile input. Each is checked before a
//! buffer is made or a byte is kept.

use std::ffi::CStr;

use framebind_core::image::{AssetPath, ImageError, Zeroizing};

/// The most bytes one `AAsset_read` is asked for. The cancel is checked between these steps.
pub(crate) const ASSET_READ_CHUNK_BYTES: usize = 256 << 10;

/// The uncompressed length that `AAsset_getLength64` answered.
///
/// # Errors
///
/// [`ImageError::Io`] for a negative length, [`ImageError::TooLarge`] for more than `max_bytes`.
pub(crate) fn check_length(length: i64, max_bytes: usize) -> Result<usize, ImageError> {
    let length = u64::try_from(length).map_err(|_| ImageError::Io)?;
    match usize::try_from(length) {
        Ok(length) if length <= max_bytes => Ok(length),
        _ => Err(ImageError::TooLarge),
    }
}

/// How many bytes an `AAsset_read` of `asked` bytes gave.
///
/// # Errors
///
/// [`ImageError::Io`] for a failed read, for 0, as the asset then ended before its length, and for
/// more than `asked`.
pub(crate) fn check_read(answer: i32, asked: usize) -> Result<usize, ImageError> {
    match usize::try_from(answer) {
        Ok(read) if read > 0 && read <= asked => Ok(read),
        _ => Err(ImageError::Io),
    }
}

/// The path with a NUL, for `AAssetManager_open`. Wiped on drop.
///
/// # Errors
///
/// [`ImageError::Malformed`] for a NUL inside the path, which `AssetPath` already refuses.
pub(crate) fn asset_name(path: &AssetPath) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let path = path.as_str().as_bytes();
    if path.contains(&0) {
        return Err(ImageError::Malformed);
    }
    // Made at its whole length, so no regrowth leaves an unwiped copy.
    let mut name = Zeroizing::new(Vec::with_capacity(path.len() + 1));
    name.extend_from_slice(path);
    name.push(0);
    Ok(name)
}

/// # Errors
///
/// [`ImageError::Malformed`] unless `name` ends in its only NUL, as [`asset_name`] makes it.
pub(crate) fn as_c_name(name: &[u8]) -> Result<&CStr, ImageError> {
    CStr::from_bytes_with_nul(name).map_err(|_| ImageError::Malformed)
}

/// Why `nativeSetAssets` installed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SetAssetsRefusal {
    /// The handle names no live host on this thread.
    DeadHost,
    NullObject,
    /// Not an `android.content.res.AssetManager`, or the class was not found.
    WrongObject,
    AlreadySet,
    /// The JVM was not found, or it is out of memory for a global reference.
    NoReference,
    /// `AAssetManager_fromJava` answered null.
    NoManager,
}

impl SetAssetsRefusal {
    pub(crate) const fn log_line(self) -> &'static str {
        match self {
            SetAssetsRefusal::DeadHost => "asset_error=DeadHost",
            SetAssetsRefusal::NullObject => "asset_error=NullObject",
            SetAssetsRefusal::WrongObject => "asset_error=WrongObject",
            SetAssetsRefusal::AlreadySet => "asset_error=AlreadySet",
            SetAssetsRefusal::NoReference => "asset_error=NoReference",
            SetAssetsRefusal::NoManager => "asset_error=NoManager",
        }
    }
}

/// The checks of `nativeSetAssets`. `installed` is whether the host already has a reader, or `None`
/// without a live host. `is_asset_manager` runs only for a non-null object, as JNI's `IsInstanceOf`
/// answers true for null.
///
/// # Errors
///
/// The first refusal that applies.
pub(crate) fn check_set_assets(
    installed: Option<bool>,
    null: bool,
    is_asset_manager: impl FnOnce() -> bool,
) -> Result<(), SetAssetsRefusal> {
    let installed = installed.ok_or(SetAssetsRefusal::DeadHost)?;
    if null {
        return Err(SetAssetsRefusal::NullObject);
    }
    if installed {
        return Err(SetAssetsRefusal::AlreadySet);
    }
    if !is_asset_manager() {
        return Err(SetAssetsRefusal::WrongObject);
    }
    Ok(())
}
