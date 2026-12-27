//! The image element: [`BuildCx::image`] shows an [`Image`] through the app's image cache, and
//! [`BuildCx::image_state`] tells where its picture stands.
//!
//! An [`Image`] is the app's handle on a picture's source: an asset, bytes in the library, a
//! file, bytes or pixels in memory, or the app's own loader. The cache decodes it off the UI
//! thread the first time an element draws it, uploads it, and the element then pushes one
//! picture each paint, fitted to its box. Nothing about a picture's source is printed: an
//! image's `Debug` shows the kind of source and a length.

use std::fmt;

use framebind_layout::LayoutStyle;
use framebind_render::geometry::Rect;
use zeroize::Zeroizing;

use super::BuildCx;
use crate::element::ElementId;
use crate::image::cache::{Drawn, ImageHandle, Loader, Source};
use crate::image::{AssetPath, FilePath, ImageError};
use crate::plugin::CancelToken;
use crate::reactive::{Memo, Signal, memo, signal};

#[cfg(doc)]
use crate::image::{MAX_DECODED_IMAGE_BYTES, MAX_ENCODED_IMAGE_BYTES, MAX_IMAGE_KEY_BYTES};

/// A picture's source, for [`BuildCx::image`]: a cheap handle to clone, kept on the UI thread.
///
/// Every element and canvas ([`Painter::image`](crate::Painter::image)) that draws a clone of
/// one image shares one decoded picture. The picture's cache entry drops at the first frame
/// after the last clone of its image is gone. What an
/// image keeps (a path, bytes, pixels, a key) is the app's: it lives as long as the image and
/// is wiped when the last clone drops; a lock does not drop it.
///
/// Its `Debug` prints the kind of source and a length, never a path, a key, a byte or a pixel.
#[derive(Clone)]
pub struct Image(ImageHandle);

impl Image {
    /// A picture in the app's own assets (the APK's `assets/` folder, an Apple bundle's
    /// `assets/`, the `assets` folder of a Linux or Windows program), read through the host's
    /// asset reader and decoded by its decoder. With either missing, the element's state is
    /// [`ImageState::Failed`] with [`ImageError::Unavailable`].
    ///
    /// # Errors
    ///
    /// The errors of [`AssetPath::new`]: a path that climbs out of the folder, is absolute or
    /// holds a refused character is [`ImageError::Malformed`], a long one
    /// [`ImageError::TooLarge`].
    pub fn from_asset(path: &str) -> Result<Image, ImageError> {
        Ok(Image::of(Source::Asset(AssetPath::new(path)?)))
    }

    /// Encoded bytes in the app's library (`include_bytes!`), decoded by the host's decoder.
    /// No platform reader is needed. The bytes are the library's own and are never wiped.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] past [`MAX_ENCODED_IMAGE_BYTES`].
    pub fn from_static(bytes: &'static [u8]) -> Result<Image, ImageError> {
        Ok(Image::of(Source::bundled(bytes)?))
    }

    /// A regular file at the absolute `path`, read through the host's file reader, which
    /// refuses anything but a regular file, and decoded by its decoder. Which file is the
    /// app's choice: the reader reads any regular file the process can read.
    ///
    /// # Errors
    ///
    /// The errors of [`FilePath::new`].
    pub fn from_file(path: &str) -> Result<Image, ImageError> {
        Ok(Image::of(Source::File(FilePath::new(path)?)))
    }

    /// Encoded bytes the app holds (a picked photo, a download), decoded by the host's
    /// decoder. The image keeps them, wiped when its last clone drops.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] past [`MAX_ENCODED_IMAGE_BYTES`]; the bytes are wiped.
    pub fn from_bytes(bytes: impl Into<Zeroizing<Vec<u8>>>) -> Result<Image, ImageError> {
        Ok(Image::of(Source::bytes(bytes.into())?))
    }

    /// Pixels the app made: `width_px` by `height_px` of premultiplied sRGB-encoded RGBA, rows
    /// top to bottom with no padding, 4 bytes a pixel. No decoder is needed: each upload copies
    /// them on the image pool. The image keeps them, wiped when its last clone drops.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] when a side is 0 or `pixels` holds another length than the
    /// sides make; [`ImageError::TooManyPixels`] past 4,096 px a side or
    /// [`MAX_DECODED_IMAGE_BYTES`]. The pixels are wiped.
    pub fn from_rgba(
        width_px: u32,
        height_px: u32,
        pixels: impl Into<Zeroizing<Vec<u8>>>,
    ) -> Result<Image, ImageError> {
        Ok(Image::of(Source::rgba(
            width_px,
            height_px,
            false,
            pixels.into(),
        )?))
    }

    /// [`Image::from_rgba`] for pixels whose every alpha is 255: the renderer may then draw the
    /// picture's inside with no blending. The claim is not checked: a pixel whose alpha is below
    /// 255 is then drawn with no blending too, covering what is under it instead of showing it
    /// through.
    ///
    /// # Errors
    ///
    /// The errors of [`Image::from_rgba`].
    pub fn from_rgba_opaque(
        width_px: u32,
        height_px: u32,
        pixels: impl Into<Zeroizing<Vec<u8>>>,
    ) -> Result<Image, ImageError> {
        Ok(Image::of(Source::rgba(
            width_px,
            height_px,
            true,
            pixels.into(),
        )?))
    }

    /// The app's own fetch of a picture's encoded bytes (a network loader among them), keyed by
    /// `key`: two images of one key share one picture. `loader` runs on an image pool thread
    /// with the job's token, which it checks between its steps and answers
    /// [`ImageError::Cancelled`] once it is cancelled; a loader that never checks holds a pool
    /// thread until it returns. Its result past [`MAX_ENCODED_IMAGE_BYTES`] is refused
    /// [`ImageError::TooLarge`], wiped. `loader`, with what it captures, can drop on a pool
    /// thread. The key is copied, compared whole and wiped when the last clone drops.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] when `key` is past [`MAX_IMAGE_KEY_BYTES`].
    pub fn from_loader(
        key: impl AsRef<[u8]>,
        loader: impl Fn(&CancelToken) -> Result<Zeroizing<Vec<u8>>, ImageError> + Send + Sync + 'static,
    ) -> Result<Image, ImageError> {
        let load: Loader = std::sync::Arc::new(loader);
        Ok(Image::of(Source::loader(key.as_ref(), load)?))
    }

    fn of(source: Source) -> Image {
        Image(ImageHandle::new(source))
    }

    pub(crate) fn handle(&self) -> &ImageHandle {
        &self.0
    }
}

/// Prints the kind of source and a length only.
impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Image").field(self.0.source()).finish()
    }
}

/// How a picture fills its element's content box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageFit {
    /// Scaled with its aspect kept until it covers the box, centred; what passes the box is
    /// cropped off.
    Cover,
    /// Scaled with its aspect kept until it fits inside the box, centred; the rest of the box
    /// shows what is under the element.
    Contain,
    /// Stretched to the box on each side.
    Fill,
}

/// Where an image element's picture stands, read through [`BuildCx::image_state`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageState {
    /// Not shown yet: waiting for a decode, decoding, waiting for its upload, or decoding again
    /// after its texture was lost.
    Loading,
    /// The picture is drawn.
    Shown,
    /// The picture cannot be shown, and why. [`ImageError::CacheFull`] passes: the picture is
    /// tried again at a later draw once the cache has room.
    Failed(ImageError),
}

impl From<Drawn> for ImageState {
    fn from(drawn: Drawn) -> ImageState {
        match drawn {
            Drawn::Loading => ImageState::Loading,
            Drawn::Shown(_) => ImageState::Shown,
            Drawn::Failed(error) => ImageState::Failed(error),
        }
    }
}

/// What an image element holds: its picture, its fit, and its state as the last paint found
/// it, with the signal the app reads it through.
pub(crate) struct ImageContent {
    pub(crate) image: Image,
    pub(crate) fit: ImageFit,
    /// What the cache answered at the element's last paint; published to `state` after the
    /// paint.
    pub(crate) drawn: ImageState,
    pub(crate) state: Signal<ImageState>,
    /// `state`, read only, for the app.
    pub(crate) memo: Memo<ImageState>,
}

/// Where a picture of `texels` (width, height) draws in `bounds` under `fit`: the rectangle it
/// covers and its source rectangle in texels.
pub(crate) fn fit_picture(fit: ImageFit, bounds: Rect, texels: (f32, f32)) -> (Rect, Rect) {
    let (tw, th) = texels;
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w: tw,
        h: th,
    };
    match fit {
        ImageFit::Fill => (bounds, whole),
        ImageFit::Cover => {
            let scale = (bounds.w / tw).max(bounds.h / th);
            let (w, h) = (bounds.w / scale, bounds.h / scale);
            let uv = Rect {
                x: (tw - w) / 2.0,
                y: (th - h) / 2.0,
                w,
                h,
            };
            (bounds, uv)
        }
        ImageFit::Contain => {
            let scale = (bounds.w / tw).min(bounds.h / th);
            let (w, h) = (tw * scale, th * scale);
            let drawn = Rect {
                x: bounds.x + (bounds.w - w) / 2.0,
                y: bounds.y + (bounds.h - h) / 2.0,
                w,
                h,
            };
            (drawn, whole)
        }
    }
}

impl BuildCx<'_> {
    /// An element showing `image`, fitted to its content box by `fit`. Its state, from
    /// [`ImageState::Loading`] to [`ImageState::Shown`] or [`ImageState::Failed`], is read
    /// through [`BuildCx::image_state`].
    ///
    /// It has no size of its own: give it one with [`bind_layout`](Self::bind_layout) (a width
    /// and a height, or one of them and the other from its parent). It is a layout leaf:
    /// children given to it are not kept. Its [`Visual::radii`](crate::Visual::radii) round
    /// the picture's corners and its opacity fades it, as they do its background; a background
    /// is drawn under the picture.
    ///
    /// The first paint that draws it with a box of some area asks the app's image cache for the
    /// picture, decoded at about the box's size in px; the decode runs off the UI thread and
    /// asks for no frame while it runs. Its arrival wakes the host, and the frame after draws
    /// it. Until then, and when it fails, the element draws nothing of the picture: a
    /// placeholder is its parent's or a widget's.
    ///
    /// Glass over it shows it, blurred; mark a secret one with [`mark_secret`](Self::mark_secret).
    ///
    /// It has no accessibility node of its own: give it [`bind_semantics`](Self::bind_semantics)
    /// with [`Role::Image`](crate::Role::Image) and a label when it means something, or hide
    /// it when a text beside it says the same.
    pub fn image(&mut self, image: Image, fit: ImageFit) -> ElementId {
        let id = self.create(None);
        let scope = self.tree.borrow().elements.get(id).and_then(|e| e.scope);
        // In the element's scope, so the signal and memo go with it.
        let make = move || {
            let state = signal(ImageState::Loading);
            (state, memo(move || state.get()))
        };
        let (state, memo) = match scope.filter(|s| s.is_alive()) {
            Some(scope) => scope.run(make),
            None => make(),
        };
        let mut tree = self.tree.borrow_mut();
        tree.set_image(
            id,
            ImageContent {
                image,
                fit,
                drawn: ImageState::Loading,
                state,
                memo,
            },
        );
        tree.set_layout(id, LayoutStyle::default());
        id
    }

    /// The state of image element `e` ([`BuildCx::image`]) as its last paint found it, as a
    /// memo: it changes after a paint that finds the picture shown, failed or loading again,
    /// and the effects it drives run before the frame ends. A picture that fails while no
    /// frame is drawn asks for one, so its state follows.
    ///
    /// The memo is made with `e` in its scope and disposed with it, so read it only from `e`'s
    /// scope or a scope below it. For an element that is not an image element, it is a new
    /// memo in the current scope that stays [`ImageState::Loading`].
    pub fn image_state(&mut self, e: ElementId) -> Memo<ImageState> {
        let found = self
            .tree
            .borrow()
            .elements
            .get(e)
            .and_then(|el| el.image.as_ref().map(|image| image.memo));
        found.unwrap_or_else(|| memo(|| ImageState::Loading))
    }
}
