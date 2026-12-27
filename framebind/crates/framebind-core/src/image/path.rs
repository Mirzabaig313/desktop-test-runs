//! `AssetPath` and `FilePath`: the checked names of a bundled asset and of a file.

use std::fmt;

use zeroize::Zeroizing;

use super::{ImageError, MAX_ASSET_PATH_BYTES, MAX_FILE_PATH_BYTES};

/// The path of an asset inside the app's asset folder, checked when made: relative, UTF-8,
/// at most [`MAX_ASSET_PATH_BYTES`], with no empty, `.` or `..` component, no leading `/` or
/// `\`, no control character (U+0000 to U+001F, U+007F) and no `:`. Both `/` and `\` separate
/// components, so neither can climb out of the folder; a `:` could name a Windows drive
/// (`C:x`, `C:\x`) or an NTFS alternate data stream (`a.png:stream`).
///
/// Names compare as written: an APK's assets are case-sensitive, and so is the asset reader of
/// Linux and Windows, while an Apple bundle on a case-insensitive volume is not, so name assets
/// in one case. Split folders with `/`: a `\` is a part of a name on Linux, and Windows' reader
/// refuses it. The path is wiped when it drops; its `Debug` prints the length only.
#[derive(Clone, PartialEq, Eq)]
pub struct AssetPath(Zeroizing<String>);

impl AssetPath {
    /// The checked path `path`.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] past [`MAX_ASSET_PATH_BYTES`], found before any copy;
    /// [`ImageError::Malformed`] for any other refused form.
    pub fn new(path: &str) -> Result<AssetPath, ImageError> {
        if path.len() > MAX_ASSET_PATH_BYTES {
            return Err(ImageError::TooLarge);
        }
        if path.chars().any(is_control) {
            return Err(ImageError::Malformed);
        }
        // On Windows a drive prefix (`C:x`, `C:\x`) makes `join` drop the asset folder, and
        // `a.png:stream` names an NTFS alternate data stream.
        if path.contains(':') {
            return Err(ImageError::Malformed);
        }
        // A leading separator makes an empty first component, so it is refused here too.
        let climbs = |part: &str| part.is_empty() || part == "." || part == "..";
        if path.split(['/', '\\']).any(climbs) {
            return Err(ImageError::Malformed);
        }
        Ok(AssetPath(Zeroizing::new(path.to_owned())))
    }

    /// The path, as it was given.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AssetPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AssetPath")
            .field("len", &self.0.len())
            .finish()
    }
}

/// The absolute path of a file, checked when made: it starts with `/`, or with a drive (one ASCII
/// letter, `:`, then `\` or `/`, as in `C:\x`), is UTF-8, holds no NUL and is at most
/// [`MAX_FILE_PATH_BYTES`]. The two forms are taken on every system, and the host's reader refuses
/// the one that is not its own ([`ImageError::Io`]): a drive path where `/` is the root, and on
/// Windows a path that starts with `/`, so `//server/share/x`, which Windows reads as a path to
/// another machine, is never opened. Which file it names is the app's choice: the host's reader
/// reads any regular file the process can read. The path is wiped when it drops; its `Debug`
/// prints the length only.
#[derive(Clone, PartialEq, Eq)]
pub struct FilePath(Zeroizing<String>);

impl FilePath {
    /// The checked path `path`.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] past [`MAX_FILE_PATH_BYTES`], found before any copy;
    /// [`ImageError::Malformed`] when it starts with neither `/` nor a drive, or holds a NUL.
    pub fn new(path: &str) -> Result<FilePath, ImageError> {
        if path.len() > MAX_FILE_PATH_BYTES {
            return Err(ImageError::TooLarge);
        }
        if !path.starts_with('/') && !starts_with_a_drive(path) {
            return Err(ImageError::Malformed);
        }
        if path.contains('\0') {
            return Err(ImageError::Malformed);
        }
        Ok(FilePath(Zeroizing::new(path.to_owned())))
    }

    /// The path, as it was given.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for FilePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilePath")
            .field("len", &self.0.len())
            .finish()
    }
}

/// Whether `path` starts with a drive and its root: `C:\` or `C:/`. `C:x` does not: it is a path
/// below the drive's working folder.
fn starts_with_a_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic())
}

/// The control characters a path refuses: U+0000 to U+001F and U+007F.
fn is_control(c: char) -> bool {
    c <= '\u{1f}' || c == '\u{7f}'
}
