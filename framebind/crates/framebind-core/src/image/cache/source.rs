//! Where a picture comes from, and the handle the app keeps: the image cache's half of a
//! picture source. The public `Image` type wraps an [`ImageHandle`].
//!
//! A source is the app's: a path, bytes behind an `Arc`, the app's pixels or a loader. The cache
//! keys its entries by it (a path or a loader key compared whole, a bundled slice by its address
//! and length, bytes and pixels by their handle's number), and every key, path and byte here is
//! wiped when its last holder drops. No `Debug` prints one: it prints the kind and a length.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the public `Image` and its element are the first makers of sources"
    )
)]

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use zeroize::Zeroizing;

use super::super::decoded::checked_len;
use super::super::{AssetPath, FilePath, ImageError, MAX_ENCODED_IMAGE_BYTES, MAX_IMAGE_KEY_BYTES};
use crate::plugin::CancelToken;

/// An app's fetch of a picture's encoded bytes, run on an image pool thread with the job's
/// token, which it checks between its steps. The closure, with what it captures, can drop on
/// that pool thread: a job holds the source until it ends, so when the app's handles and the
/// cache's entry are gone first, the job's reference is the last.
pub(crate) type Loader =
    Arc<dyn Fn(&CancelToken) -> Result<Zeroizing<Vec<u8>>, ImageError> + Send + Sync>;

/// The numbers that name `from_bytes` and `from_rgba` sources: from 1, never reused.
static LAST_SOURCE: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// How many image handles dropped on this thread: the release note the image caches of
    /// this thread read at their next frame, when they look for entries with no handle left.
    /// Const-initialised with no destructor, so a handle's drop allocates nothing.
    static HANDLES_DROPPED: Cell<u64> = const { Cell::new(0) };
}

/// The release note: how many handles dropped on this thread so far.
pub(super) fn handles_dropped() -> u64 {
    HANDLES_DROPPED.with(Cell::get)
}

/// A picture's source.
pub(crate) enum Source {
    /// An asset of the app's bundle, read through the host's asset reader.
    Asset(AssetPath),
    /// Bytes in the app's library.
    Static(&'static [u8]),
    /// A file, read through the host's file reader.
    File(FilePath),
    /// Encoded bytes the app holds.
    Bytes {
        id: u64,
        bytes: Arc<Zeroizing<Vec<u8>>>,
    },
    /// Premultiplied sRGB-encoded RGBA the app made: no decode.
    Rgba {
        id: u64,
        width_px: u32,
        height_px: u32,
        opaque: bool,
        pixels: Arc<Zeroizing<Vec<u8>>>,
    },
    /// The app's own fetch, keyed by the app's key.
    Loader {
        key: Zeroizing<Vec<u8>>,
        load: Loader,
    },
}

impl Source {
    /// Bytes in the app's library.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] past [`MAX_ENCODED_IMAGE_BYTES`].
    pub(crate) fn bundled(bytes: &'static [u8]) -> Result<Source, ImageError> {
        if bytes.len() > MAX_ENCODED_IMAGE_BYTES {
            return Err(ImageError::TooLarge);
        }
        Ok(Source::Static(bytes))
    }

    /// Encoded bytes the app holds; they are wiped when the source's last holder drops.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] past [`MAX_ENCODED_IMAGE_BYTES`]; the bytes are wiped.
    pub(crate) fn bytes(bytes: Zeroizing<Vec<u8>>) -> Result<Source, ImageError> {
        if bytes.len() > MAX_ENCODED_IMAGE_BYTES {
            return Err(ImageError::TooLarge);
        }
        Ok(Source::Bytes {
            id: next_id(),
            bytes: Arc::new(bytes),
        })
    }

    /// Pixels the app made, `width_px` by `height_px`, 4 bytes a pixel.
    ///
    /// # Errors
    ///
    /// The errors of [`DecodedImage::new`](super::super::DecodedImage::new); the pixels are
    /// wiped.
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

    /// The app's fetch `load`, keyed by `key`, which is copied and wiped when the source's last
    /// holder drops.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] when `key` is past [`MAX_IMAGE_KEY_BYTES`], found before any
    /// copy.
    pub(crate) fn loader(key: &[u8], load: Loader) -> Result<Source, ImageError> {
        if key.len() > MAX_IMAGE_KEY_BYTES {
            return Err(ImageError::TooLarge);
        }
        Ok(Source::Loader {
            key: Zeroizing::new(key.to_vec()),
            load,
        })
    }

    /// Whether `self` and `other` name one picture, so they share one cache entry: paths and
    /// loader keys compared whole, a bundled slice by its address and length, bytes and pixels
    /// by their number.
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

    /// Whether the cache keeps this source's encoded bytes while the keep switch is on: a read
    /// or a fetch costs a platform call, while bundled, held and made pictures are kept by the
    /// app.
    pub(super) fn keeps_encoded(&self) -> bool {
        matches!(
            self,
            Source::Asset(_) | Source::File(_) | Source::Loader { .. }
        )
    }
}

/// Prints the kind and a length: never a path, a key, a byte or a pixel.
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

/// An app's handle on a source: cheap to clone, UI thread only. The cache's entries hold it
/// weakly, so the frame after its last clone drops, the entry drops too.
#[derive(Clone)]
pub(crate) struct ImageHandle(pub(super) Rc<HandleShared>);

/// What the clones of one handle share.
pub(crate) struct HandleShared {
    pub(super) source: Arc<Source>,
    /// The entry this handle found last: its cache, its index and its number, so a draw finds
    /// it with no search while it lives.
    pub(super) binding: Cell<Option<Binding>>,
}

/// Where a handle's entry was: checked against the entry before use.
#[derive(Clone, Copy)]
pub(super) struct Binding {
    pub(super) cache: u64,
    pub(super) index: u32,
    pub(super) entry: u64,
}

impl ImageHandle {
    /// A handle on `source`.
    pub(crate) fn new(source: Source) -> ImageHandle {
        ImageHandle(Rc::new(HandleShared {
            source: Arc::new(source),
            binding: Cell::new(None),
        }))
    }

    /// The handle's source.
    pub(crate) fn source(&self) -> &Source {
        &self.0.source
    }
}

impl Drop for HandleShared {
    /// Leaves the release note for the caches of this thread.
    fn drop(&mut self) {
        HANDLES_DROPPED.with(|n| n.set(n.get().wrapping_add(1)));
    }
}
