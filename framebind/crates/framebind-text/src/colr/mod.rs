//! COLRv1 color glyphs (OpenType `COLR` version 1) drawn on the CPU.
//!
//! ttf-parser walks a glyph's paint graph (`Face::paint_color_glyph`) and calls a
//! [`Painter`]; [`ColrRaster`] is that painter. It keeps a premultiplied `f32` RGBA canvas,
//! a stack of offscreen layers for `PaintComposite`, a stack of clip coverage masks (glyph
//! outlines and clip boxes, intersected) and a stack of transforms. Paths are rasterised to
//! antialiased coverage by zeno; gradients are evaluated at each pixel centre.
//!
//! Coordinates: the painter receives font units (y up). `font_to_px` maps them to the
//! canvas (y down), and the transforms of the paint graph compose inside it. Outlines are
//! transformed into pixel space before rasterising; a gradient maps each pixel centre back
//! into its own font space through the inverse of the transform current when it is painted.
//!
//! Colors: palette 0 (resolved by ttf-parser, which also multiplies a stop's or a solid's
//! alpha into the palette alpha); the foreground (palette index 0xFFFF) is whatever the caller
//! passes to `paint_color_glyph`. Interpolation and compositing are premultiplied sRGB, as
//! browsers and Skia do for COLRv1 (the spec asks for linear light).
//!
//! Layers composite over the whole canvas, without re-applying the clips that enclose them
//! (see `pop_layer` for when that differs from compositing within the clip).
//!
//! Robustness: nesting is capped at [`MAX_DEPTH`] per stack and the offscreen buffers at
//! [`MAX_STACK_BYTES`]. A push past either cap, or a transform that is not finite, is ignored
//! together with its matching pop, and so is every push nested inside it; nothing is painted
//! until it is popped (a graph that deep, or that broken, is not trusted to draw sensibly).
//! Non-finite geometry paints nothing. Each of these sets [`ColrRaster::degraded`]. A glyph
//! whose walk would visit too many paints is never walked (see [`budget`]); should a walk
//! still make more than [`MAX_PAINT_CALLS`] calls, the painter ignores the rest and reports
//! itself degraded, so the pixel work stays bounded either way. A canvas of zero size, larger than [`MAX_SIDE`], or with a non-finite
//! `font_to_px` is a no-op whose [`ColrRaster::finish`] is empty.

mod budget;
mod canvas;
mod composite;
mod glyph;
mod gradient;
mod path;

pub(crate) use glyph::{ColrGlyph, draw};

use ttf_parser::colr::{ClipBox, CompositeMode, Paint, Painter};
use ttf_parser::{GlyphId, OutlineBuilder, Transform};

use canvas::Canvas;
use gradient::{ColorLine, Geometry, Gradient, sweep_degrees};
use path::{Path, PathBuilder};

/// The largest canvas side drawn: the color atlas rejects glyphs of 1024 px or more.
pub(crate) const MAX_SIDE: u32 = 1023;

/// The most layers, clips or transforms (each) that may be nested.
pub(crate) const MAX_DEPTH: usize = 64;

/// The most bytes the layer and clip stacks may hold together (the canvas itself not
/// counted): 64 layers of a 48 px glyph take 2.4 MB, a 1023 px glyph fits 4 layers.
pub(crate) const MAX_STACK_BYTES: usize = 64 << 20;

/// The palette color glyphs are drawn with.
const PALETTE: u16 = 0;

/// The most [`Painter`] calls one drawing takes: a paint makes at most four (a composite
/// pushes and pops two layers), so a walk within [`budget::MAX_PAINT_VISITS`] stays under it.
pub(crate) const MAX_PAINT_CALLS: u64 = 4 * budget::MAX_PAINT_VISITS + 16;

/// A 2D affine transform: `(x, y)` maps to `(a·x + c·y + e, b·x + d·y + f)`, the layout of
/// ttf-parser's [`Transform`] and the `COLR` Affine2x3 (xx, yx, xy, yy, dx, dy).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Affine {
    pub(crate) const IDENTITY: Affine = Affine {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// `self` after `inner`: the result applies `inner` first. A paint graph's transform
    /// composes as `current.compose(child)`.
    pub(crate) fn compose(self, inner: Affine) -> Affine {
        Affine {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            e: self.a * inner.e + self.c * inner.f + self.e,
            f: self.b * inner.e + self.d * inner.f + self.f,
        }
    }

    /// The inverse, or `None` when the transform is singular (it flattens the plane) or not
    /// finite.
    pub(crate) fn invert(self) -> Option<Affine> {
        let det = f64::from(self.a) * f64::from(self.d) - f64::from(self.b) * f64::from(self.c);
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / det;
        let (a, b, c, d) = (
            f64::from(self.a),
            f64::from(self.b),
            f64::from(self.c),
            f64::from(self.d),
        );
        let (e, f) = (f64::from(self.e), f64::from(self.f));
        let out = Affine {
            a: (d * inv) as f32,
            b: (-b * inv) as f32,
            c: (-c * inv) as f32,
            d: (a * inv) as f32,
            e: ((c * f - d * e) * inv) as f32,
            f: ((b * e - a * f) * inv) as f32,
        };
        out.is_finite().then_some(out)
    }

    pub(crate) fn apply(self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    fn is_finite(self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f]
            .iter()
            .all(|v| v.is_finite())
    }
}

impl From<Transform> for Affine {
    fn from(t: Transform) -> Self {
        Affine {
            a: t.a,
            b: t.b,
            c: t.c,
            d: t.d,
            e: t.e,
            f: t.f,
        }
    }
}

/// Where glyph outlines come from: the font's `Face` (see its impl), or synthetic shapes in
/// tests. The raster holds a reference for the duration of one paint.
pub(crate) trait GlyphOutlines {
    /// Emits the outline of `glyph` in font units; false when it has none.
    fn outline(&self, glyph: GlyphId, builder: &mut dyn OutlineBuilder) -> bool;
}

impl GlyphOutlines for ttf_parser::Face<'_> {
    fn outline(&self, glyph: GlyphId, builder: &mut dyn OutlineBuilder) -> bool {
        self.outline_glyph(glyph, builder).is_some()
    }
}

/// Pushes ignored and still waiting for their pops: past a cap, not finite, or nested inside
/// another ignored push (of any stack). ttf-parser nests every push and pop across all
/// three stacks, so once one push is ignored, all pushes until its pop are too, and each
/// stack's counter matches its own pops.
#[derive(Default)]
struct Ignored {
    layers: usize,
    clips: usize,
    transforms: usize,
}

/// A [`Painter`] that draws a COLR paint graph into a premultiplied RGBA canvas.
///
/// Build it with [`ColrRaster::new`] and [`ColrRaster::with_outlines`] (the face, for
/// `PaintGlyph` outlines), pass it to `Face::paint_color_glyph`, then take the pixels with
/// [`ColrRaster::finish`].
pub(crate) struct ColrRaster<'f> {
    width: u32,
    height: u32,
    outlines: Option<&'f dyn GlyphOutlines>,
    base: Canvas,
    /// Offscreen layers and the mode each composites onto the one below with.
    layers: Vec<(CompositeMode, Canvas)>,
    /// Clip coverage, each entry already intersected with the ones below it.
    clips: Vec<Vec<u8>>,
    /// Font units to pixels: `font_to_px`, then each pushed transform composed inside it.
    transforms: Vec<Affine>,
    ignored: Ignored,
    /// Something could not be drawn faithfully (see [`ColrRaster::degraded`]).
    degraded: bool,
    /// The last outline, until a clip or a paint uses it.
    pending: Option<Path>,
    scratch: zeno::Scratch,
    /// [`Painter`] calls so far (see [`MAX_PAINT_CALLS`]).
    calls: u64,
}

impl<'f> ColrRaster<'f> {
    /// A transparent `width` x `height` canvas. `font_to_px` maps font units (y up) to pixels
    /// (y down), so it normally has a negative `d`.
    pub(crate) fn new(width: u32, height: u32, font_to_px: Affine) -> Self {
        let usable = width > 0
            && height > 0
            && width <= MAX_SIDE
            && height <= MAX_SIDE
            && font_to_px.is_finite();
        let (width, height) = if usable { (width, height) } else { (0, 0) };
        ColrRaster {
            width,
            height,
            outlines: None,
            base: Canvas::new(width, height),
            layers: Vec::new(),
            clips: Vec::new(),
            transforms: vec![font_to_px],
            ignored: Ignored::default(),
            degraded: !usable,
            pending: None,
            scratch: zeno::Scratch::new(),
            calls: 0,
        }
    }

    /// Counts one [`Painter`] call; true when the budget is spent, which degrades the drawing
    /// and makes every later call a no-op (the result is thrown away then).
    fn spent(&mut self) -> bool {
        self.calls += 1;
        let spent = self.calls > MAX_PAINT_CALLS;
        self.degraded |= spent;
        spent
    }

    /// The glyph outlines `PaintGlyph` (and COLRv0 layers) refer to. Without them every
    /// outline is empty.
    pub(crate) fn with_outlines(mut self, outlines: &'f dyn GlyphOutlines) -> Self {
        self.outlines = Some(outlines);
        self
    }

    /// The pixels: premultiplied sRGB RGBA8, row-major, `width * height * 4` bytes (empty for
    /// a no-op canvas). Layers still open are composited first.
    pub(crate) fn finish(mut self) -> Vec<u8> {
        if self.is_empty() {
            return Vec::new();
        }
        while let Some((mode, src)) = self.layers.pop() {
            let dst = match self.layers.last_mut() {
                Some((_, canvas)) => canvas,
                None => &mut self.base,
            };
            composite::composite_canvas(mode, &src, dst);
        }
        self.base.to_rgba8()
    }

    /// Paints a gradient into the current region (the pending outline, else the clips).
    pub(crate) fn paint_gradient(&mut self, gradient: &Gradient) {
        let pending = self.pending.take();
        if self.is_empty() || self.skip_paint() {
            return;
        }
        if !gradient.is_finite() {
            self.degraded = true;
            return;
        }
        let Some(shader) = gradient.shader() else {
            return;
        };
        // The gradient lives in the font space of this paint: map pixel centres back into it.
        let Some(to_font) = self.current().invert() else {
            return;
        };
        self.fill(pending, |x, y| {
            let (fx, fy) = to_font.apply(x as f32 + 0.5, y as f32 + 0.5);
            shader.at(fx, fy)
        });
    }

    /// Whether the drawing may be incomplete or wrong, so the caller should fall back (to the
    /// glyph's plain outline): the canvas was unusable (zero size, over [`MAX_SIDE`], or a
    /// non-finite `font_to_px`), a push was ignored (past [`MAX_DEPTH`] or
    /// [`MAX_STACK_BYTES`], or a non-finite transform), a paint was skipped inside an ignored
    /// push, or an outline, clip box or gradient had non-finite numbers. A gradient the spec
    /// says not to draw (ill-formed or degenerate) is drawn faithfully as nothing and does not
    /// count.
    pub(crate) fn degraded(&self) -> bool {
        self.degraded
    }

    /// Bytes held by the layer and clip stacks.
    pub(crate) fn stack_bytes(&self) -> usize {
        let pixels = self.width as usize * self.height as usize;
        self.layers.len() * pixels * std::mem::size_of::<canvas::Pixel>()
            + self.clips.len() * pixels
    }

    fn is_empty(&self) -> bool {
        self.width == 0
    }

    fn suppressed(&self) -> bool {
        self.ignored.layers + self.ignored.clips + self.ignored.transforms > 0
    }

    /// Whether a paint is skipped (inside an ignored push); that degrades the drawing.
    fn skip_paint(&mut self) -> bool {
        let skip = self.suppressed();
        self.degraded |= skip;
        skip
    }

    fn current(&self) -> Affine {
        // Never empty: the first entry is `font_to_px` and is never popped.
        self.transforms.last().copied().unwrap_or(Affine::IDENTITY)
    }

    /// Whether one more stack entry of `bytes` fits the depth cap (`depth` entries so far)
    /// and the memory budget.
    fn fits(&self, depth: usize, bytes: usize) -> bool {
        depth < MAX_DEPTH && self.stack_bytes() + bytes <= MAX_STACK_BYTES
    }

    /// `path`'s coverage within the current clip.
    fn clipped_coverage(&mut self, path: &Path) -> Vec<u8> {
        let mut mask = path.coverage(self.width, self.height, &mut self.scratch);
        if let Some(clip) = self.clips.last() {
            canvas::intersect(&mut mask, clip);
        }
        mask
    }

    /// Draws `shade` source-over onto the current layer, within the pending outline if there
    /// is one, and within the clips.
    fn fill(
        &mut self,
        pending: Option<Path>,
        shade: impl FnMut(usize, usize) -> Option<canvas::Pixel>,
    ) {
        let mut owned = pending.map(|path| self.clipped_coverage(&path));
        let coverage = owned.as_deref().or(self.clips.last().map(Vec::as_slice));
        let target = match self.layers.last_mut() {
            Some((_, canvas)) => canvas,
            None => &mut self.base,
        };
        target.fill(coverage, shade);
        if let Some(mask) = &mut owned {
            crate::atlas::wipe(mask);
        }
    }

    fn push_clip_path(&mut self, path: &Path) {
        let bytes = self.width as usize * self.height as usize;
        if self.is_empty() {
            return;
        }
        if self.suppressed() || !self.fits(self.clips.len(), bytes) {
            self.ignored.clips += 1;
            self.degraded = true;
            return;
        }
        let mask = self.clipped_coverage(path);
        self.clips.push(mask);
    }
}

/// The clips still open are wiped when the raster goes (the canvases wipe themselves): the
/// coverage of a glyph's outlines can tell what text was shown.
impl Drop for ColrRaster<'_> {
    fn drop(&mut self) {
        for clip in &mut self.clips {
            crate::atlas::wipe(clip);
        }
    }
}

impl<'a> Painter<'a> for ColrRaster<'_> {
    /// Keeps the outline for the next `push_clip` or `paint`, which uses it up: a paint after
    /// a nested `PaintGlyph` has been popped fills the clip region, not that stale outline.
    fn outline_glyph(&mut self, glyph_id: GlyphId) {
        if self.spent() {
            return;
        }
        if self.is_empty() {
            return;
        }
        let mut builder = PathBuilder::new(self.current(), self.width, self.height);
        let path = match self.outlines {
            Some(outlines) if outlines.outline(glyph_id, &mut builder) => builder.finish(),
            _ => Path::empty(),
        };
        self.degraded |= !path.is_finite();
        self.pending = Some(path);
    }

    /// Fills the pending outline (COLRv0 layers) or, without one, the clip region (COLRv1).
    fn paint(&mut self, paint: Paint<'a>) {
        if self.spent() {
            return;
        }
        let gradient = match paint {
            Paint::Solid(color) => {
                let pending = self.pending.take();
                if self.is_empty() || self.skip_paint() {
                    return;
                }
                let color = canvas::premultiply(color);
                self.fill(pending, |_, _| Some(color));
                return;
            }
            Paint::LinearGradient(g) => Gradient {
                geometry: Geometry::Linear {
                    p0: (g.x0, g.y0),
                    p1: (g.x1, g.y1),
                    p2: (g.x2, g.y2),
                },
                line: ColorLine::new(g.stops(PALETTE, &[]), g.extend),
            },
            Paint::RadialGradient(g) => Gradient {
                geometry: Geometry::Radial {
                    c0: (g.x0, g.y0),
                    r0: g.r0,
                    c1: (g.x1, g.y1),
                    r1: g.r1,
                },
                line: ColorLine::new(g.stops(PALETTE, &[]), g.extend),
            },
            Paint::SweepGradient(g) => Gradient {
                geometry: Geometry::Sweep {
                    center: (g.center_x, g.center_y),
                    start: sweep_degrees(g.start_angle),
                    end: sweep_degrees(g.end_angle),
                },
                line: ColorLine::new(g.stops(PALETTE, &[]), g.extend),
            },
        };
        self.paint_gradient(&gradient);
    }

    /// Intersects the clip with the pending outline (an empty clip without one).
    fn push_clip(&mut self) {
        if self.spent() {
            return;
        }
        let path = self.pending.take().unwrap_or_else(Path::empty);
        self.push_clip_path(&path);
    }

    /// Intersects the clip with a box in the current font space.
    fn push_clip_box(&mut self, clipbox: ClipBox) {
        if self.spent() {
            return;
        }
        let ClipBox {
            x_min,
            y_min,
            x_max,
            y_max,
        } = clipbox;
        let corners = [
            (x_min, y_min),
            (x_max, y_min),
            (x_max, y_max),
            (x_min, y_max),
        ];
        let path = Path::polygon(&corners, self.current(), self.width, self.height);
        self.degraded |= !path.is_finite();
        self.push_clip_path(&path);
    }

    fn pop_clip(&mut self) {
        if self.spent() {
            return;
        }
        if self.ignored.clips > 0 {
            self.ignored.clips -= 1;
        } else if let Some(mut clip) = self.clips.pop() {
            crate::atlas::wipe(&mut clip);
        }
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        if self.spent() {
            return;
        }
        if self.is_empty() {
            return;
        }
        let bytes =
            self.width as usize * self.height as usize * std::mem::size_of::<canvas::Pixel>();
        if self.suppressed() || !self.fits(self.layers.len(), bytes) {
            self.ignored.layers += 1;
            self.degraded = true;
            return;
        }
        self.layers
            .push((mode, Canvas::new(self.width, self.height)));
    }

    /// Composites the top layer onto the one below (or the canvas) with its mode, over the
    /// whole canvas: the clips enclosing the layer are not applied again. Its content was
    /// clipped when painted, and clipping again would square the coverage of antialiased
    /// edges. ttf-parser wraps every `PaintComposite` in its own SrcOver layer, so the source
    /// and its backdrop lie under the same clips. Within that order this is exact for
    /// SrcOver, Src, Dest and every blend mode. The intersection-type modes (Clear, SrcIn,
    /// DestIn, SrcOut, DestOut, SrcAtop, DestAtop, Xor) can differ from compositing within
    /// the clip by a one-pixel antialiased fringe along the clip edge.
    fn pop_layer(&mut self) {
        if self.spent() {
            return;
        }
        if self.ignored.layers > 0 {
            self.ignored.layers -= 1;
            return;
        }
        let Some((mode, src)) = self.layers.pop() else {
            return;
        };
        let dst = match self.layers.last_mut() {
            Some((_, canvas)) => canvas,
            None => &mut self.base,
        };
        composite::composite_canvas(mode, &src, dst);
    }

    fn push_transform(&mut self, transform: Transform) {
        if self.spent() {
            return;
        }
        let composed = self.current().compose(Affine::from(transform));
        if self.suppressed() || !composed.is_finite() || self.transforms.len() > MAX_DEPTH {
            self.ignored.transforms += 1;
            self.degraded = true;
            return;
        }
        self.transforms.push(composed);
    }

    fn pop_transform(&mut self) {
        if self.spent() {
            return;
        }
        if self.ignored.transforms > 0 {
            self.ignored.transforms -= 1;
        } else if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }
}

#[cfg(test)]
mod tests;
