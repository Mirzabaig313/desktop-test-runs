//! Why a picture is not shown.

use std::fmt;

/// Why a picture could not be read, decoded or shown. `Display` prints a fixed sentence and never a
/// path or content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageError {
    /// The encoded bytes, a path or a loader's key are over their limit
    /// ([`MAX_ENCODED_IMAGE_BYTES`](super::MAX_ENCODED_IMAGE_BYTES),
    /// [`MAX_ASSET_PATH_BYTES`](super::MAX_ASSET_PATH_BYTES),
    /// [`MAX_FILE_PATH_BYTES`](super::MAX_FILE_PATH_BYTES),
    /// [`MAX_IMAGE_KEY_BYTES`](super::MAX_IMAGE_KEY_BYTES)).
    TooLarge,
    /// The source ([`MAX_SOURCE_SIDE_PX`](super::MAX_SOURCE_SIDE_PX),
    /// [`MAX_SOURCE_PIXELS`](super::MAX_SOURCE_PIXELS)) or the decoded picture
    /// ([`MAX_IMAGE_SIDE_PX`](super::MAX_IMAGE_SIDE_PX),
    /// [`MAX_DECODED_IMAGE_BYTES`](super::MAX_DECODED_IMAGE_BYTES)) has too many pixels.
    TooManyPixels,
    /// The bytes cannot be decoded completely, a pixel buffer does not match its sides, or a path
    /// has a form that is refused.
    Malformed,
    /// The platform's decoder does not read this format.
    Unsupported,
    /// The platform's decoder failed, for example because it ran out of memory.
    Platform,
    /// The GPU could not hold the picture.
    OutOfMemory,
    /// No decoder, asset reader or file reader is installed for the source.
    Unavailable,
    /// There is no such asset or file.
    NotFound,
    /// The asset or file could not be read, or it is not a regular file.
    Io,
    /// The app's loader failed.
    Load,
    /// The work was cancelled.
    Cancelled,
    /// The image cache is full of pictures that are on the screen.
    CacheFull,
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ImageError::TooLarge => "the image or its path is over its limit",
            ImageError::TooManyPixels => "the image has more pixels than its limit",
            ImageError::Malformed => "the image or its path is malformed",
            ImageError::Unsupported => "the image format is not supported",
            ImageError::Platform => "the platform's image decoder failed",
            ImageError::OutOfMemory => "the GPU could not hold the image",
            ImageError::Unavailable => "no image decoder or reader is installed",
            ImageError::NotFound => "the image asset or file does not exist",
            ImageError::Io => "the image asset or file could not be read",
            ImageError::Load => "the image's loader failed",
            ImageError::Cancelled => "the image work was cancelled",
            ImageError::CacheFull => "the image cache is full",
        })
    }
}

impl std::error::Error for ImageError {}
