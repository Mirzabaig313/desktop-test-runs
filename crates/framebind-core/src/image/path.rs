//! Checked paths of bundled assets and of files.

use std::fmt;

use zeroize::Zeroizing;

use super::{ImageError, MAX_ASSET_PATH_BYTES, MAX_FILE_PATH_BYTES};

/// The path of an asset inside the app's asset folder. It is relative, has at most
/// [`MAX_ASSET_PATH_BYTES`] and cannot leave the folder. Empty, `.` and `..` components, a leading
/// separator, control characters and `:` are refused.
///
/// Split folders with `/`. A `\` is refused by the reader on Windows and is part of a name on
/// Linux. Use one letter case: Apple volumes can ignore the case, and the other platforms do not.
///
/// The path is wiped when it drops, and `Debug` prints only its length.
#[derive(Clone, PartialEq, Eq)]
pub struct AssetPath(Zeroizing<String>);

impl AssetPath {
    /// Checks `path`.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] past [`MAX_ASSET_PATH_BYTES`]. [`ImageError::Malformed`] for a path
    /// that is refused.
    pub fn new(path: &str) -> Result<AssetPath, ImageError> {
        if path.len() > MAX_ASSET_PATH_BYTES {
            return Err(ImageError::TooLarge);
        }
        if path.chars().any(is_control) {
            return Err(ImageError::Malformed);
        }
        // On Windows, joining `C:x` drops the asset folder, and `a.png:stream` names an alternate
        // data stream.
        if path.contains(':') {
            return Err(ImageError::Malformed);
        }
        // A leading separator gives an empty first component.
        let climbs = |part: &str| part.is_empty() || part == "." || part == "..";
        if path.split(['/', '\\']).any(climbs) {
            return Err(ImageError::Malformed);
        }
        Ok(AssetPath(Zeroizing::new(path.to_owned())))
    }

    /// The path as it was given.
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

/// The absolute path of a file. It starts with `/` or with a drive such as `C:\`, holds no NUL and
/// has at most [`MAX_FILE_PATH_BYTES`].
///
/// Both forms are accepted everywhere, and the host's reader refuses the one that is foreign to its
/// system with [`ImageError::Io`]. Windows thus never opens `//server/share/x`, a path to another
/// machine. The reader opens any regular file that the process can read, so the choice of the path
/// is up to the app.
///
/// The path is wiped when it drops, and `Debug` prints only its length.
#[derive(Clone, PartialEq, Eq)]
pub struct FilePath(Zeroizing<String>);

impl FilePath {
    /// Checks `path`.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] past [`MAX_FILE_PATH_BYTES`]. [`ImageError::Malformed`] when it
    /// starts with neither `/` nor a drive, or holds a NUL.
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

    /// The path as it was given.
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

/// `C:x` does not count. It is relative to the drive's working folder.
fn starts_with_a_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic())
}

fn is_control(c: char) -> bool {
    c <= '\u{1f}' || c == '\u{7f}'
}
