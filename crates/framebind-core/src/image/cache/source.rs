//! The sources of pictures, and the handle behind the public `Image` type.
//!
//! The cache finds an entry by its source ([`Source::same_key`]). Paths, keys and bytes are wiped
//! when their last holder drops, and `Debug` prints only their length.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use zeroize::Zeroizing;

use super::super::decoded::checked_len;
use super::super::{AssetPath, FilePath, ImageError, MAX_ENCODED_IMAGE_BYTES, MAX_IMAGE_KEY_BYTES};
use crate::plugin::CancelToken;

/// Fetches the encoded bytes of a picture on a pool thread. It can also be dropped there, with
/// everything it captures, when a job is its last holder.
pub(crate) type Loader =
    Arc<dyn Fn(&CancelToken) -> Result<Zeroizing<Vec<u8>>, ImageError> + Send + Sync>;

static LAST_SOURCE: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// How many image handles were dropped on this thread. The caches look for entries without a
    /// handle when it moves.
    static HANDLES_DROPPED: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn handles_dropped() -> u64 {
    HANDLES_DROPPED.with(Cell::get)
}

pub(crate) enum Source {
    /// In the app's bundle, read by the host's asset reader.
    Asset(AssetPath),
    /// Bytes in the app's binary.
    Static(&'static [u8]),
    /// Read by the host's file reader.
    File(FilePath),
    /// Encoded bytes the app holds.
    Bytes {
        id: u64,
        bytes: Arc<Zeroizing<Vec<u8>>>,
    },
    /// Premultiplied sRGB-encoded RGBA, which needs no decoder.
    Rgba {
        id: u64,
        width_px: u32,
        height_px: u32,
        opaque: bool,
        pixels: Arc<Zeroizing<Vec<u8>>>,
    },
    /// The app's own loader, with its key.
    Loader {
        key: Zeroizing<Vec<u8>>,
        load: Loader,
    },
}

impl Source {
    /// Fails with [`ImageError::TooLarge`] past [`MAX_ENCODED_IMAGE_BYTES`], as [`Source::bytes`]
    /// does.
    pub(crate) fn bundled(bytes: &'static [u8]) -> Result<Source, ImageError> {
        if bytes.len() > MAX_ENCODED_IMAGE_BYTES {
            return Err(ImageError::TooLarge);
        }
        Ok(Source::Static(bytes))
    }

    pub(crate) fn bytes(bytes: Zeroizing<Vec<u8>>) -> Result<Source, ImageError> {
        if bytes.len() > MAX_ENCODED_IMAGE_BYTES {
            return Err(ImageError::TooLarge);
        }
        Ok(Source::Bytes {
            id: next_id(),
            bytes: Arc::new(bytes),
        })
    }

    /// Fails like [`DecodedImage::new`](super::super::DecodedImage::new).
    pub(crate) fn rgba(
        width_px: u32,
        height_px: u32,
        opaque: bool,
        pixels: Zeroizing<Vec<u8>>,
    ) -> Result<Source, ImageError> {
        if pixels.len() != checked_len(width_px, height_px)? {
            return Err(ImageError::Malformed);
        }
        Ok(Source::Rgba {
            id: next_id(),
            width_px,
            height_px,
            opaque,
            pixels: Arc::new(pixels),
        })
    }

    /// Fails with [`ImageError::TooLarge`] past [`MAX_IMAGE_KEY_BYTES`].
    pub(crate) fn loader(key: &[u8], load: Loader) -> Result<Source, ImageError> {
        if key.len() > MAX_IMAGE_KEY_BYTES {
            return Err(ImageError::TooLarge);
        }
        Ok(Source::Loader {
            key: Zeroizing::new(key.to_vec()),
            load,
        })
    }

    /// Whether both name the same picture and share an entry. Paths and keys are compared whole, a
    /// bundled slice by its address, and bytes and pixels by their id.
    pub(super) fn same_key(&self, other: &Source) -> bool {
        match (self, other) {
            (Source::Asset(a), Source::Asset(b)) => a == b,
            (Source::Static(a), Source::Static(b)) => {
                std::ptr::eq(a.as_ptr(), b.as_ptr()) && a.len() == b.len()
            }
            (Source::File(a), Source::File(b)) => a == b,
            (Source::Bytes { id: a, .. }, Source::Bytes { id: b, .. })
            | (Source::Rgba { id: a, .. }, Source::Rgba { id: b, .. }) => a == b,
            (Source::Loader { key: a, .. }, Source::Loader { key: b, .. }) => a == b,
            _ => false,
        }
    }

    /// Whether encoded bytes are worth keeping. The app holds the other sources itself.
    pub(super) fn keeps_encoded(&self) -> bool {
        matches!(
            self,
            Source::Asset(_) | Source::File(_) | Source::Loader { .. }
        )
    }
}

/// Prints the kind and a length only.
impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, len) = match self {
            Source::Asset(path) => ("Asset", path.as_str().len()),
            Source::Static(bytes) => ("Static", bytes.len()),
            Source::File(path) => ("File", path.as_str().len()),
            Source::Bytes { bytes, .. } => ("Bytes", bytes.len()),
            Source::Rgba { pixels, .. } => ("Rgba", pixels.len()),
            Source::Loader { key, .. } => ("Loader", key.len()),
        };
        f.debug_struct(kind).field("len", &len).finish()
    }
}

fn next_id() -> u64 {
    LAST_SOURCE.fetch_add(1, Ordering::Relaxed) + 1
}

/// The app's handle on a source, for the UI thread. The cache holds it weakly.
#[derive(Clone)]
pub(crate) struct ImageHandle(pub(super) Rc<HandleShared>);

pub(crate) struct HandleShared {
    pub(super) source: Arc<Source>,
    /// The entry found last, which saves a search.
    pub(super) binding: Cell<Option<Binding>>,
}

/// May be out of date. Compared with the entry before use.
#[derive(Clone, Copy)]
pub(super) struct Binding {
    pub(super) cache: u64,
    pub(super) index: u32,
    pub(super) entry: u64,
}

impl ImageHandle {
    pub(crate) fn new(source: Source) -> ImageHandle {
        ImageHandle(Rc::new(HandleShared {
            source: Arc::new(source),
            binding: Cell::new(None),
        }))
    }

    pub(crate) fn source(&self) -> &Source {
        &self.0.source
    }
}

impl Drop for HandleShared {
    fn drop(&mut self) {
        HANDLES_DROPPED.with(|n| n.set(n.get().wrapping_add(1)));
    }
}
