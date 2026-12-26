//! The image a render draws into, with the count of writes that a later quad covers whole.

use super::blend::{blend_into, encode_pixel};
use super::depth_buffer::DepthTest;
use super::image::Image;
use super::shaders::SurfacePx;
use crate::clip::PixelRect;
use crate::geometry::Size;

/// What [`render`](super::render) returns: the image, and how much of the work it did a later
/// quad covered whole.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Rendered {
    /// The surface after every write.
    pub image: Image,
    /// The pixel writes that a later quad covers whole: the work of the "hidden" class of the
    /// cost model, counted by writes. Only a write of a quad (plain or rounded) hides what is
    /// under it, and only where its colour has alpha 1, which an antialiased edge pixel, a
    /// translucent fill and an alpha of 254 of 255 do not. A glyph texel, a colour glyph texel,
    /// a line and a shadow hide nothing even at alpha 1, though a quad hides their writes. The
    /// clear is not a write. A pixel written four times, the last by a quad of alpha 1, adds
    /// three, whatever the kinds and alphas of the three before it.
    ///
    /// It is an upper bound of what an opaque path can remove: a path that draws only the
    /// interiors of large quads, clear of fractional edges, borders and corners, hides less.
    pub hidden_writes: u64,
}

/// An [`Image`] being drawn: every write goes through [`Target::write`], which blends it and
/// keeps, for each pixel, how many writes since its last hiding write are still unhidden.
pub(crate) struct Target {
    image: Image,
    /// Per pixel, the writes since the last hiding write, that one included.
    unhidden: Vec<u32>,
    hidden_writes: u64,
    /// The rectangles a `LOAD` pass draws in, or the place a backdrop draw is scissored to; a write
    /// outside them is dropped. `None` draws everywhere, as a `CLEAR` pass does.
    inside: Option<Vec<PixelRect>>,
    /// The depth test of the opaque path's depth mode; `None` draws with no depth test, as the
    /// colour-only pass does.
    pub(super) depth: Option<DepthTest>,
    /// How the shaders drawing into it map its pixels to the surface's.
    pass: SurfacePx,
}

impl Target {
    pub(crate) fn new(image: Image) -> Self {
        let pixels = image.width as usize * image.height as usize;
        Self {
            image,
            unhidden: vec![0; pixels],
            hidden_writes: 0,
            inside: None,
            depth: None,
            pass: SurfacePx::MainPass,
        }
    }

    /// How the shaders drawing into it map its pixels to the surface's: the position shaders' draws
    /// read it, and the target of the main pass is the surface.
    pub(crate) fn pass(&self) -> SurfacePx {
        self.pass
    }

    /// Makes the later writes one glass surface's backdrop draws: mapped by `pass`, and scissored to
    /// the surface's `place`, so a write outside it is dropped.
    #[cfg(any(test, feature = "glass"))]
    pub(crate) fn draw_backdrop_of(&mut self, pass: SurfacePx, place: PixelRect) {
        self.pass = pass;
        self.inside = Some(vec![place]);
    }

    /// Makes the target a `LOAD` pass over the image it holds: the pixels of `cleared` are set
    /// to `clear` (a `LOAD` keeps the old content, so the old frame's pixels would otherwise
    /// stay under the new draws), and later writes outside `drawn` are dropped. The pixels
    /// outside both are kept as they are. A correct pass clears every pixel it draws in, so
    /// `cleared` holds `drawn`; a test passes less to show what that omission leaves.
    pub(crate) fn load_inside(
        &mut self,
        cleared: &[PixelRect],
        drawn: &[PixelRect],
        clear: [u8; 4],
    ) {
        for rect in cleared {
            for y in rect.rows() {
                for x in rect.columns() {
                    self.image.pixel_mut(x, y).copy_from_slice(&clear);
                }
            }
        }
        self.inside = Some(drawn.to_vec());
    }

    pub(crate) fn size(&self) -> Size {
        self.image.size()
    }

    pub(crate) fn width(&self) -> u32 {
        self.image.width
    }

    pub(crate) fn height(&self) -> u32 {
        self.image.height
    }

    /// One draw's write of the premultiplied linear `src` at pixel `(x, y)`. `may_hide` is true
    /// for a quad's write, the only kind that hides what is under it when its alpha is 1; the
    /// caller says so, as the colour cannot tell a quad from a glyph.
    pub(crate) fn write(&mut self, x: u32, y: u32, src: [f32; 4], may_hide: bool) {
        if !self.admits(x, y) {
            return;
        }
        let slot = &mut self.unhidden[y as usize * self.image.width as usize + x as usize];
        if may_hide && src[3] >= 1.0 {
            self.hidden_writes += u64::from(*slot);
            *slot = 1;
        } else {
            *slot += 1;
        }
        blend_into(self.image.pixel_mut(x, y), src);
    }

    /// An interior's write: the colour as it is, with blending off, so the destination is not
    /// read. The pixels are encoded as a blend at alpha 1 encodes them.
    pub(super) fn write_flat(&mut self, x: u32, y: u32, src: [f32; 4]) {
        if self.admits(x, y) {
            let flat = encode_pixel(src.map(|v| v.clamp(0.0, 1.0)));
            self.image.pixel_mut(x, y).copy_from_slice(&flat);
        }
    }

    /// Whether a write at `(x, y)` is drawn: inside the `LOAD` pass's rectangles and passing the
    /// depth test.
    fn admits(&mut self, x: u32, y: u32) -> bool {
        if let Some(rects) = &self.inside
            && !rects
                .iter()
                .any(|r| r.columns().contains(&x) && r.rows().contains(&y))
        {
            return false;
        }
        self.passes_depth(x, y)
    }

    fn passes_depth(&mut self, x: u32, y: u32) -> bool {
        self.depth.as_mut().is_none_or(|depth| depth.admits(x, y))
    }

    pub(crate) fn finish(self) -> Rendered {
        Rendered {
            image: self.image,
            hidden_writes: self.hidden_writes,
        }
    }
}
