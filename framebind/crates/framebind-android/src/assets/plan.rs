//! The pure half of an asset read and of `nativeSetAssets`: the checks of what the platform
//! answers and of what Kotlin hands over. It calls nothing of the platform, so the build
//! machine tests it.
//!
//! An asset's length and every count a read answers are hostile input: each is checked here
//! before a buffer is made or a byte is kept.

use std::ffi::CStr;

use framebind_core::image::{AssetPath, ImageError, Zeroizing};

/// The most bytes one `AAsset_read` is asked for: 256 KiB. A read of a large asset goes in
/// steps of this size, so the job's cancel is checked between them and one platform call
/// inflates no more than this.
pub(crate) const ASSET_READ_CHUNK_BYTES: usize = 256 << 10;

/// The asset's length as `AAsset_getLength64` answered it (the uncompressed length), checked
/// against the reader's cap before any byte is read.
///
/// # Errors
///
/// [`ImageError::Io`] for a negative length (the platform's failure);
/// [`ImageError::TooLarge`] for more than `max_bytes`.
pub(crate) fn check_length(length: i64, max_bytes: usize) -> Result<usize, ImageError> {
    let length = u64::try_from(length).map_err(|_| ImageError::Io)?;
    match usize::try_from(length) {
        Ok(length) if length <= max_bytes => Ok(length),
        _ => Err(ImageError::TooLarge),
    }
}

/// The bytes one `AAsset_read` of `asked` bytes (more than 0) answered it read.
///
/// # Errors
///
/// [`ImageError::Io`] for a negative answer (a failed read), for 0 (the asset ended before
/// its length) and for more than `asked` (an answer past what was asked is never trusted).
pub(crate) fn check_read(answer: i32, asked: usize) -> Result<usize, ImageError> {
    match usize::try_from(answer) {
        Ok(read) if read > 0 && read <= asked => Ok(read),
        _ => Err(ImageError::Io),
    }
}

/// The name `AAssetManager_open` gets: the path's bytes and a NUL, wiped when it drops.
///
/// # Errors
///
/// [`ImageError::Malformed`] for a NUL inside the path, which `AssetPath` already refuses.
pub(crate) fn asset_name(path: &AssetPath) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let path = path.as_str().as_bytes();
    if path.contains(&0) {
        return Err(ImageError::Malformed);
    }
    // Made at its whole length at once, so no regrowth leaves an unwiped copy of the path.
    let mut name = Zeroizing::new(Vec::with_capacity(path.len() + 1));
    name.extend_from_slice(path);
    name.push(0);
    Ok(name)
}

/// The name as the C string it holds.
///
/// # Errors
///
/// [`ImageError::Malformed`] unless `name` ends in its only NUL ([`asset_name`] makes it so).
pub(crate) fn as_c_name(name: &[u8]) -> Result<&CStr, ImageError> {
    CStr::from_bytes_with_nul(name).map_err(|_| ImageError::Malformed)
}

/// Why `nativeSetAssets` installed nothing. Each has a fixed log line with no data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SetAssetsRefusal {
    /// The handle names no live host on this thread.
    DeadHost,
    /// The object is null.
    NullObject,
    /// The object is not an `android.content.res.AssetManager`, or the class is not found.
    WrongObject,
    /// The host already holds an asset reader.
    AlreadySet,
    /// The JVM could not be found, or no global reference could be made (out of memory).
    NoReference,
    /// `AAssetManager_fromJava` answered null.
    NoManager,
}

impl SetAssetsRefusal {
    /// The fixed line logged for the refusal.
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

/// The checks of `nativeSetAssets`, in order: `installed` is `None` for a handle with no live
/// host, otherwise whether the host holds an asset reader; `null` whether the object is null;
/// `is_asset_manager` asks the JVM whether it is an `AssetManager`, and is called only for a
/// live host with no reader yet and a non-null object (JNI's `IsInstanceOf` answers true for
/// null).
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
