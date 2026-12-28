//! The image element: [`BuildCx::image`] shows an [`Image`] through the app's image cache, which
//! decodes it off the UI thread the first time an element draws it.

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

/// A picture's source, for [`BuildCx::image`]. A cheap handle to clone. All elements and canvases
/// ([`Painter::image`](crate::Painter::image)) that draw clones of one image share one decoded
/// picture.
///
/// The path, bytes, pixels or key it holds live as long as the image and are wiped when the last
/// clone drops. A lock does not drop them. `Debug` prints only the kind of source and a length.
#[derive(Clone)]
pub struct Image(ImageHandle);

impl Image {
    /// A picture in the app's bundled assets, read and decoded by the host. If the host has no
    /// reader or decoder, the element's state is [`ImageState::Failed`] with
    /// [`ImageError::Unavailable`].
    ///
    /// # Errors
    ///
    /// Those of [`AssetPath::new`]: [`ImageError::Malformed`] for a path that is absolute, climbs
    /// out of the folder or holds a refused character, [`ImageError::TooLarge`] for a long one.
    pub fn from_asset(path: &str) -> Result<Image, ImageError> {
        Ok(Image::of(Source::Asset(AssetPath::new(path)?)))
    }

    /// Encoded bytes in the app's binary (`include_bytes!`), decoded by the host. They are never
    /// wiped.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] past [`MAX_ENCODED_IMAGE_BYTES`].
    pub fn from_static(bytes: &'static [u8]) -> Result<Image, ImageError> {
        Ok(Image::of(Source::bundled(bytes)?))
    }

    /// A regular file at the absolute `path`, read and decoded by the host. The reader opens any
    /// regular file the process can read, so the app must decide which paths to allow.
    ///
    /// # Errors
    ///
    /// The errors of [`FilePath::new`].
    pub fn from_file(path: &str) -> Result<Image, ImageError> {
        Ok(Image::of(Source::File(FilePath::new(path)?)))
    }

    /// Encoded bytes the app holds, such as a picked photo, decoded by the host. They are wiped
    /// when the last clone drops.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooLarge`] past [`MAX_ENCODED_IMAGE_BYTES`]. The bytes are wiped.
    pub fn from_bytes(bytes: impl Into<Zeroizing<Vec<u8>>>) -> Result<Image, ImageError> {
        Ok(Image::of(Source::bytes(bytes.into())?))
    }

    /// Pixels the app made: `width_px` by `height_px` of premultiplied sRGB-encoded RGBA, 4 bytes a
    /// pixel, rows from top to bottom without padding. They are wiped when the last clone drops.
    ///
    /// # Errors
    ///
    /// [`ImageError::Malformed`] when a side is 0 or `pixels` has the wrong length, and
    /// [`ImageError::TooManyPixels`] past 4,096 px a side or [`MAX_DECODED_IMAGE_BYTES`]. The
    /// pixels are wiped.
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

    /// [`Image::from_rgba`] for pixels whose alpha is always 255, which the renderer may draw
    /// without blending. This is not checked: a pixel with a lower alpha then covers what is under
    /// it.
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

    /// A picture whose encoded bytes `loader` fetches, for example from the network. Two images
    /// with the same `key` share one picture.
    ///
    /// `loader` runs on an image pool thread. It should check its token between steps and return
    /// [`ImageError::Cancelled`] once cancelled, or it holds the thread until it returns. A result
    /// past [`MAX_ENCODED_IMAGE_BYTES`] is refused as [`ImageError::TooLarge`] and wiped. `loader`
    /// may drop on a pool thread. The key is wiped when the last clone drops.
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

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Image").field(self.0.source()).finish()
    }
}

/// How a picture fills its element's content box. `Cover` and `Contain` keep its aspect ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageFit {
    /// Covers the box, centred. What reaches past the box is cropped.
    Cover,
    /// Fits inside the box, centred.
    Contain,
    /// Stretched to the box.
    Fill,
}

/// The state of an image element's picture, read through [`BuildCx::image_state`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageState {
    /// Not shown yet, or decoding again after its texture was lost.
    Loading,
    /// The picture is drawn.
    Shown,
    /// The picture cannot be shown. [`ImageError::CacheFull`] is temporary: a later draw tries
    /// again.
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

/// An image element's picture, fit and state.
pub(crate) struct ImageContent {
    pub(crate) image: Image,
    pub(crate) fit: ImageFit,
    /// The state at the last paint, published to `state` afterwards.
    pub(crate) drawn: ImageState,
    pub(crate) state: Signal<ImageState>,
    /// `state`, read only, for the app.
    pub(crate) memo: Memo<ImageState>,
}

/// Where a picture of `texels` (width, height) draws in `bounds`, and its source rectangle in
/// texels.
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
    /// An element that shows `image`, fitted to its content box by `fit`. [`BuildCx::image_state`]
    /// tells whether the picture is loading, shown or failed.
    ///
    /// It has no size of its own, so give it one with [`bind_layout`](Self::bind_layout). It keeps
    /// no children. [`Visual::radii`](crate::Visual::radii) round the picture's corners, and a
    /// background is drawn under it.
    ///
    /// The first paint with a visible box asks for the picture, decoded at about the box's size in
    /// px. Until it arrives, and when it fails, the element draws nothing in its place.
    ///
    /// Glass over it shows it blurred, so mark a secret picture with
    /// [`mark_secret`](Self::mark_secret).
    ///
    /// It has no accessibility node of its own. Give it [`bind_semantics`](Self::bind_semantics)
    /// with [`Role::Image`](crate::Role::Image) and a label if it means something.
    pub fn image(&mut self, image: Image, fit: ImageFit) -> ElementId {
        let id = self.create(None);
        let scope = self.tree.borrow().elements.get(id).and_then(|e| e.scope);
        // In the element's scope, so that the signal and the memo go with it.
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

    /// The state of the image element `e` as its last paint found it. The effects it drives run
    /// before the frame ends.
    ///
    /// The memo is disposed with `e`, so read it only from `e`'s scope or below. For another kind
    /// of element it always reads [`ImageState::Loading`].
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
