//! `colrpaint`: COLR color glyphs (OpenType `COLR`) drawn on the CPU; it becomes a crate of
//! its own after 0.1.0.
//!
//! read-fonts walks a glyph's paint graph, or its version 0 layers (each a glyph outline filled
//! with one palette color), (`ColorGlyph::paint`) and calls a [`PaintSink`]; [`ColrRaster`] is
//! that sink. It keeps a premultiplied `f32` RGBA canvas, a stack of
//! offscreen layers for `PaintComposite`, a stack of clip coverage masks (glyph outlines and
//! clip boxes, intersected) and a stack of transforms. Paths are rasterised to antialiased
//! coverage by zeno; gradients are evaluated at each pixel centre.
//!
//! Coordinates: the sink receives font units (y up). `font_to_px` maps them to the canvas
//! (y down), and the transforms of the paint graph compose inside it. Outlines are drawn by
//! read-fonts in font units and transformed into pixel space before rasterising; a gradient
//! maps each pixel centre back into its own font space through the inverse of the transform
//! current when it is painted.
//!
//! Colors: read-fonts hands over a palette index and an alpha. The raster resolves the index
//! in palette 0 ([`ColrRaster::with_palette`]) and the foreground (index 0xFFFF) as opaque
//! black, and multiplies the alpha into the color's 8-bit alpha, truncated to a whole value.
//! An index the palette does not hold degrades the drawing.
//! Interpolation and compositing are premultiplied sRGB, as browsers and Skia do for COLRv1
//! (the spec asks for linear light).
//!
//! Gradients come in read-fonts' form: stops sorted and normalised to 0..1, a linear gradient
//! as two points (the third point of the table already applied), a sweep in clockwise
//! degrees, which [`gradient`] turns back to the table's counter-clockwise ones.
//!
//! Layers composite over the whole canvas, without re-applying the clips that enclose them
//! (see `pop_layer` for when that differs from compositing within the clip).
//!
//! Robustness: nesting is capped at [`MAX_DEPTH`] per stack and the offscreen buffers at
//! [`MAX_STACK_BYTES`]. A push past either cap or a transform that is not finite is ignored
//! together with its matching pop, and so is every push nested inside it; nothing is painted until it is popped (a graph
//! that deep, or that broken, is not trusted to draw sensibly). Non-finite geometry paints
//! nothing. An outline of more than [`MAX_OUTLINE_POINTS`] points, one that needs more working
//! memory than the painter grants, one past the glyph's outline budget, or one whose
//! flattening makes more than [`MAX_FLATTEN_POINTS`] points is not drawn. Each of these sets
//! [`ColrRaster::degraded`]. A glyph whose walk would visit too many paints is never walked
//! (see [`budget`]); should a walk still make more than [`MAX_PAINT_CALLS`] calls, the sink
//! ignores the rest and reports itself degraded, so the pixel work stays bounded either way. A
//! canvas of zero size, larger than [`MAX_SIDE`], or with a non-finite `font_to_px` is a no-op
//! whose [`ColrRaster::finish`] is empty.

mod budget;
mod canvas;
mod composite;
mod glyph;
mod gradient;
mod path;

pub(crate) use glyph::{ColrGlyph, Records, draw};
#[cfg(test)]
pub(crate) use glyph::{MAX_CHARSTRING_OUTLINES, MAX_COLOR_GLYPH_POINTS};

use read_fonts::model::glyph::color::{Brush, Color, CompositeMode, PaintSink};
use read_fonts::model::glyph::outline::PathSink;
use read_fonts::types::{BoundingBox, GlyphId, Matrix};

use crate::raster::outline::MAX_OUTLINE_POINTS;
use canvas::Canvas;
use gradient::Gradient;
use path::{MAX_FLATTEN_POINTS, Path, PathBuilder, Rows};

/// The largest canvas side drawn: the color atlas rejects glyphs of 1024 px or more.
pub(crate) const MAX_SIDE: u32 = 1023;

/// The most layers, clips or transforms (each) that may be nested.
pub(crate) const MAX_DEPTH: usize = 64;

/// The most bytes the layer and clip stacks may hold together (the canvas itself not
/// counted): 64 layers of a 48 px glyph take 2.4 MB, a 1023 px glyph fits 4 layers.
pub(crate) const MAX_STACK_BYTES: usize = 64 << 20;

/// The most [`PaintSink`] calls one drawing takes. read-fonts makes at most four calls per
/// paint it visits, and two more for a clip box at the root, so a walk within
/// [`budget::MAX_PAINT_VISITS`] stays under it. A composite is one visit and four calls (two
/// layers pushed and popped); a PaintGlyph over a PaintTransform over a gradient is three
/// visits and five calls (the clip, the transform, the fill, and the two pops).
pub(crate) const MAX_PAINT_CALLS: u64 = 4 * budget::MAX_PAINT_VISITS + 16;

/// The palette index that means the foreground ("the text color").
const FOREGROUND_INDEX: u16 = 0xFFFF;

/// What the foreground paints with: opaque black, as for COLR version 0 layers. Color glyphs
/// are never tinted with the text color.
const FOREGROUND: [u8; 4] = [0, 0, 0, 255];

/// A 2D affine transform: `(x, y)` maps to `(a·x + c·y + e, b·x + d·y + f)`, the layout of
/// read-fonts' [`Matrix`] and the `COLR` Affine2x3 (xx, yx, xy, yy, dx, dy).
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

impl From<Matrix<f32>> for Affine {
    fn from(m: Matrix<f32>) -> Self {
        Affine {
            a: m.xx,
            b: m.yx,
            c: m.xy,
            d: m.yy,
            e: m.dx,
            f: m.dy,
        }
    }
}

/// What an outline source found for a glyph.
enum OutlineFound {
    /// The outline was drawn into the sink.
    Drawn,
    /// The glyph has no outline, or it could not be read: it covers nothing.
    Absent,
    /// The outline needs more working memory than the painter grants, or the glyph's outline
    /// budget is spent: it is not drawn, or not kept.
    Refused,
}

/// Where glyph outlines come from: the font's model ([`glyph::ModelOutlines`]), or synthetic shapes
/// in tests. The raster holds it for the duration of one paint. It also keeps the colour
/// glyph's outline budget, which the outlines it draws and the points their flattening makes
/// both spend.
trait GlyphOutlines {
    /// Draws the outline of `glyph` in font units into `sink`.
    fn outline(&mut self, glyph: GlyphId, sink: &mut dyn PathSink) -> OutlineFound;

    /// The points left in the budget for flattening; unbounded unless the source keeps a
    /// budget.
    fn points_left(&self) -> usize {
        usize::MAX
    }

    /// Spends `points` of the budget.
    fn spend(&mut self, points: usize) {
        let _ = points;
    }
}

/// Pushes ignored and still waiting for their pops: past a cap, not finite, or nested inside
/// another ignored push (of any stack). read-fonts nests every push and pop across all three
/// stacks, so once one push is ignored, all pushes until its pop are too, and each stack's
/// counter matches its own pops.
#[derive(Default)]
struct Ignored {
    layers: usize,
    clips: usize,
    transforms: usize,
}

/// A [`PaintSink`] that draws a COLR paint graph into a premultiplied RGBA canvas.
///
/// Build it with [`ColrRaster::new`], [`ColrRaster::with_palette`] and
/// [`ColrRaster::with_outlines`], pass it to `ColorGlyph::paint`, then take the pixels with
/// [`ColrRaster::finish`].
pub(crate) struct ColrRaster<'f> {
    width: u32,
    height: u32,
    /// Palette 0's colors.
    palette: &'f [Color],
    outlines: Option<&'f mut (dyn GlyphOutlines + 'f)>,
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
    scratch: zeno::Scratch,
    /// [`PaintSink`] calls so far (see [`MAX_PAINT_CALLS`]).
    calls: u64,
    /// Which way zeno walks the paths' shapes.
    rows: Rows,
}

impl<'f> ColrRaster<'f> {
    /// A transparent `width` x `height` canvas with no palette and no outlines. `font_to_px`
    /// maps font units (y up) to pixels (y down), so it normally has a negative `d`.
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
            palette: &[],
            outlines: None,
            base: Canvas::new(width, height),
            layers: Vec::new(),
            clips: Vec::new(),
            transforms: vec![font_to_px],
            ignored: Ignored::default(),
            degraded: !usable,
            scratch: zeno::Scratch::new(),
            calls: 0,
            rows: Rows::TopDown,
        }
    }

    /// The colors palette indices name: the font's palette 0.
    pub(crate) fn with_palette(mut self, palette: &'f [Color]) -> Self {
        self.palette = palette;
        self
    }

    /// The glyph outlines clips and glyph fills refer to. Without them every outline is
    /// empty.
    fn with_outlines(mut self, outlines: &'f mut (dyn GlyphOutlines + 'f)) -> Self {
        self.outlines = Some(outlines);
        self
    }

    /// Rasterises every path y up, as swash rasterised `COLR` version 0 layers, so their
    /// coverage is swash's. Only for a drawing whose transform is `font_to_px` alone: a version 0
    /// glyph's paint has no transform.
    fn bottom_up(mut self) -> Self {
        self.rows = Rows::BottomUp;
        self
    }

    /// Counts one [`PaintSink`] call; true when the budget is spent, which degrades the
    /// drawing and makes every later call a no-op (the result is thrown away then).
    fn spent(&mut self) -> bool {
        self.calls += 1;
        let spent = self.calls > MAX_PAINT_CALLS;
        self.degraded |= spent;
        spent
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

    /// Paints a gradient into the current clip region.
    pub(crate) fn paint_gradient(&mut self, gradient: &Gradient) {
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
        self.fill_clip(|x, y| {
            let (fx, fy) = to_font.apply(x as f32 + 0.5, y as f32 + 0.5);
            shader.at(fx, fy)
        });
    }

    /// Whether the drawing may be incomplete or wrong, so the caller should fall back (to the
    /// glyph's plain outline): the canvas was unusable (zero size, over [`MAX_SIDE`], or a
    /// non-finite `font_to_px`), a push was ignored (past [`MAX_DEPTH`] or
    /// [`MAX_STACK_BYTES`], or a non-finite transform), a paint was skipped inside an ignored
    /// push, a color index was not in the palette, an outline was over
    /// [`MAX_OUTLINE_POINTS`], its working memory or the glyph's outline budget, its
    /// flattening over [`MAX_FLATTEN_POINTS`], or an outline, clip box or gradient had
    /// non-finite numbers. A gradient
    /// the spec says not to draw (ill-formed or degenerate) is drawn faithfully as nothing and
    /// does not count.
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

    /// The premultiplied color of palette 0's `index` (the foreground for 0xFFFF) with
    /// `alpha` multiplied into its 8-bit alpha, truncated to a whole value; `None` when the
    /// palette has no such entry.
    fn color(&self, index: u16, alpha: f32) -> Option<canvas::Pixel> {
        let [r, g, b, a] = if index == FOREGROUND_INDEX {
            FOREGROUND
        } else {
            let c = self.palette.get(usize::from(index))?;
            [c.red, c.green, c.blue, c.alpha]
        };
        // A float-to-int cast saturates: NaN and negative alphas give 0, large ones 255.
        let a = ((f32::from(a) / 255.0) * alpha * 255.0) as u8;
        Some(canvas::premultiply([r, g, b, a]))
    }

    /// The path of `glyph`'s outline under the current transform; empty, and the drawing
    /// degraded, when the outline cannot be kept. Its flattening may make at most
    /// [`MAX_FLATTEN_POINTS`] points, and no more than the outline budget has left; what it
    /// makes is spent from that budget.
    fn glyph_path(&mut self, glyph: GlyphId) -> Path {
        let mut builder = PathBuilder::new(self.current(), self.width, self.height);
        let Some(outlines) = self.outlines.as_deref_mut() else {
            return Path::empty();
        };
        let path = match outlines.outline(glyph, &mut builder) {
            OutlineFound::Drawn => {
                let path = builder.finish(MAX_FLATTEN_POINTS.min(outlines.points_left()));
                outlines.spend(path.flattened());
                path
            }
            OutlineFound::Absent => Path::empty(),
            OutlineFound::Refused => {
                self.degraded = true;
                Path::empty()
            }
        };
        self.degraded |= !path.is_usable();
        path
    }

    /// `path`'s coverage within the current clip.
    fn clipped_coverage(&mut self, path: &Path) -> Vec<u8> {
        let mut mask = path.coverage(self.width, self.height, &mut self.scratch, self.rows);
        if let Some(clip) = self.clips.last() {
            canvas::intersect(&mut mask, clip);
        }
        mask
    }

    /// Draws `shade` source-over onto the current layer, within the clips.
    fn fill_clip(&mut self, shade: impl FnMut(usize, usize) -> Option<canvas::Pixel>) {
        let coverage = self.clips.last().map(Vec::as_slice);
        let target = match self.layers.last_mut() {
            Some((_, canvas)) => canvas,
            None => &mut self.base,
        };
        target.fill(coverage, shade);
    }

    /// Pushes a clip of the coverage `path` gives: ignored, and the drawing degraded, past
    /// the caps or inside an ignored push.
    fn push_clip_path(&mut self, path: impl FnOnce(&mut Self) -> Path) {
        let bytes = self.width as usize * self.height as usize;
        if self.is_empty() {
            return;
        }
        if self.suppressed() || !self.fits(self.clips.len(), bytes) {
            self.ignored.clips += 1;
            self.degraded = true;
            return;
        }
        let path = path(self);
        let mask = self.clipped_coverage(&path);
        self.clips.push(mask);
    }

    /// `brush`'s gradient with its colors resolved; `None` when a stop's color is not in the
    /// palette (and for a solid, which is no gradient).
    fn gradient(&self, brush: Brush<'_>) -> Option<Gradient> {
        let (stops, extend) = gradient::stops_of(&brush)?;
        let colors = stops
            .iter()
            .take(gradient::MAX_STOPS)
            .map(|s| Some((s.offset, self.color(s.palette_index, s.alpha)?)));
        let stops: Option<Vec<_>> = colors.collect();
        Gradient::from_brush(&brush, stops?, extend)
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

impl PaintSink for ColrRaster<'_> {
    fn push_transform(&mut self, transform: Matrix<f32>) {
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

    /// Intersects the clip with the glyph's outline (an empty clip when it has none).
    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        if self.spent() {
            return;
        }
        self.push_clip_path(|raster| raster.glyph_path(glyph));
    }

    /// Intersects the clip with a box in the current font space.
    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        if self.spent() {
            return;
        }
        let BoundingBox {
            x_min,
            y_min,
            x_max,
            y_max,
        } = clip_box;
        let corners = [
            (x_min, y_min),
            (x_max, y_min),
            (x_max, y_max),
            (x_min, y_max),
        ];
        self.push_clip_path(|raster| {
            let path = Path::polygon(&corners, raster.current(), raster.width, raster.height);
            raster.degraded |= !path.is_usable();
            path
        });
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

    /// Fills the clip region with `brush`.
    fn fill(&mut self, brush: Brush<'_>) {
        if self.spent() || self.is_empty() {
            return;
        }
        if let Brush::Solid {
            palette_index,
            alpha,
        } = brush
        {
            if self.skip_paint() {
                return;
            }
            let Some(color) = self.color(palette_index, alpha) else {
                self.degraded = true;
                return;
            };
            self.fill_clip(|_, _| Some(color));
            return;
        }
        match self.gradient(brush) {
            Some(gradient) => self.paint_gradient(&gradient),
            None => self.degraded = true,
        }
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        if self.spent() || self.is_empty() {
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
    /// edges. read-fonts wraps every `PaintComposite` in its own SrcOver layer, so the source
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
}

#[cfg(test)]
mod tests;
