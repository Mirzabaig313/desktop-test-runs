//! The image a render draws into.

use super::blend::{blend_into, encode_pixel};
use super::depth_buffer::DepthTest;
use super::image::Image;
use super::shaders::SurfacePx;
use crate::clip::PixelRect;
use crate::geometry::Size;

/// What [`render`](super::render) returns.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Rendered {
    /// The surface after every write.
    pub image: Image,
    /// The pixel writes that a later quad covers whole. Only a quad's write with alpha 1 hides what
    /// is under it, so an antialiased edge does not, and neither does a glyph, a line, a picture or
    /// a shadow. A pixel written four times, the last by an opaque quad, adds three.
    ///
    /// It is an upper bound of what the opaque path saves, which draws only the interiors of large
    /// quads.
    pub hidden_writes: u64,
}

/// An [`Image`] being drawn, with the count of writes that are hidden later.
pub(crate) struct Target {
    image: Image,
    /// For each pixel, the writes since the last hiding one, that one included.
    unhidden: Vec<u32>,
    hidden_writes: u64,
    /// Writes outside these rectangles are dropped: the area of a `LOAD` pass or a scissor. `None`
    /// draws everywhere.
    inside: Option<Vec<PixelRect>>,
    /// The depth test of the opaque path.
    pub(super) depth: Option<DepthTest>,
    /// How the shaders map the target's pixels to the surface's.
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

    pub(crate) fn pass(&self) -> SurfacePx {
        self.pass
    }

    /// The later writes are of one glass surface's backdrop, scissored to `place`.
    #[cfg(any(test, feature = "glass"))]
    pub(crate) fn draw_backdrop_of(&mut self, pass: SurfacePx, place: PixelRect) {
        self.pass = pass;
        self.inside = Some(vec![place]);
    }

    /// Makes the target a `LOAD` pass: sets the pixels of `cleared` to `clear` and drops later
    /// writes outside `drawn`. A correct pass clears every pixel it draws in, and a test clears
    /// fewer to show what that leaves.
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

    /// Blends the premultiplied linear `src` at `(x, y)`. `may_hide` is true for a quad, the only
    /// kind whose opaque pixels count as hiding.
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

    /// Writes an interior's colour with blending off.
    pub(super) fn write_flat(&mut self, x: u32, y: u32, src: [f32; 4]) {
        if self.admits(x, y) {
            let flat = encode_pixel(src.map(|v| v.clamp(0.0, 1.0)));
            self.image.pixel_mut(x, y).copy_from_slice(&flat);
        }
    }

    /// Whether a write at `(x, y)` is drawn.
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
