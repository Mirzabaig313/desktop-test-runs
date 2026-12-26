//! `colrpaint`: COLR color glyphs (OpenType `COLR`) drawn on the CPU; it becomes a crate of
//! its own after 0.1.0.
//!
//! read-fonts walks a glyph's paint graph, or its version 0 layers (each a glyph outline filled
//! with one palette color), (`ColorGlyph::paint`) and calls a [`PaintSink`]; [`ColrRaster`] is
//! that sink. It keeps a premultiplied `f32` RGBA canvas, a stack of
//! offscreen layers for `PaintComposite`, a stack of clip coverage masks (glyph outlines and
//! clip boxes, intersected) and a stack of transforms. Paths are rasterised to antialiased
//! coverage by [`crate::raster::fill`]; gradients are evaluated at each pixel centre.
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
//! Every pass over pixels is held to the box it can change ([`area`]): a clip's mask to its path's
//! box within the clip around it, a paint to its clip, a layer to the clip it is pushed in, and
//! compositing to what was painted on the two canvases. A glyph of many paints keeps the coverage
//! of its outlines until it is drawn ([`kept`]), as the costliest emoji paint each of theirs twice.
//! The paths of a glyph share one list of commands, and its clips the block of the last one that
//! went, wiped: half the emoji have 13 of each or more.
//!
//! Layers composite over all they hold, without re-applying the clips that enclose them
//! (see `pop_layer` for when that differs from compositing within the clip).
//!
//! Robustness: nesting is capped at [`MAX_DEPTH`] per stack and the offscreen buffers at
//! [`MAX_STACK_BYTES`]. A push past either cap or a transform that is not finite is ignored
//! together with its matching pop, and so is every push nested inside it; nothing is painted until
//! it is popped (a graph that deep, or that broken, is not trusted to draw sensibly). Non-finite
//! geometry paints nothing. An outline of more than [`MAX_OUTLINE_POINTS`] points, one that needs more working
//! memory than the painter grants, or one whose flattening makes more than
//! [`MAX_FLATTEN_POINTS`] points is not drawn. Each of these sets [`ColrRaster::degraded`].
//! A glyph has a budget of work for its outlines and one for the passes over its pixels
//! ([`ColorWork`]), and each step is taken from its own before it is done; past either the sink
//! ignores the rest of the walk and reports itself degraded. A glyph whose walk would visit too
//! many paints is never walked (see [`budget`]), and a walk that still makes more than
//! [`MAX_PAINT_CALLS`] calls ends as one past the budget does. A canvas of zero size, larger than [`MAX_SIDE`], or with a non-finite `font_to_px` is a no-op
//! whose [`ColrRaster::finish`] is empty.

mod area;
mod budget;
mod canvas;
mod composite;
mod glyph;
mod gradient;
mod kept;
mod path;

pub(crate) use glyph::{ColrGlyph, Records, draw};

use read_fonts::model::glyph::color::{Brush, Color, CompositeMode, PaintSink};
use read_fonts::model::glyph::outline::PathSink;
use read_fonts::types::{BoundingBox, GlyphId, Matrix};

use crate::raster::fill::FillGrid;
use crate::raster::outline::MAX_OUTLINE_POINTS;
use crate::raster::wiped::WipedBytes;
use crate::raster::work::{ColorWork, Work};
use area::Area;
use canvas::{Canvas, Clip};
use gradient::Gradient;
use kept::{KeptMasks, MaskKey};
use path::{Commands, MAX_FLATTEN_POINTS, Path, PathBuilder, Rows};

/// The largest canvas side drawn: the color atlas rejects glyphs of 1024 px or more.
pub(crate) const MAX_SIDE: u32 = 1023;

/// The most layers, clips or transforms (each) that may be nested.
pub(crate) const MAX_DEPTH: usize = 64;

/// The most bytes the layer and clip stacks may hold together, each counted by its box (the canvas
/// itself not counted): 64 layers over the whole of a 48 px glyph take 2.4 MB, and a 1023 px glyph
/// fits 4 of them.
///
/// Two blocks that are used again come on top. One is that of a clip that went, a byte for each pixel
/// of the canvas at most (1 MB at 1023 px): it waits for the next clip, or holds one smaller than
/// itself, and there is one such block at a time, as the clips inside that one are smaller still. The
/// other is the last path's list of commands.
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
    /// The outline needs more working memory than the painter grants, or more work than the
    /// glyph's budget has left: it is not drawn, or not kept.
    Refused,
}

/// Where glyph outlines come from: the font's model ([`glyph::ModelOutlines`]), or synthetic shapes
/// in tests. The raster holds it for the duration of one paint.
trait GlyphOutlines {
    /// Draws the outline of `glyph` in font units into `sink`.
    fn outline(&mut self, glyph: GlyphId, sink: &mut dyn PathSink) -> OutlineFound;
}

/// What a step costs for each pixel it touches, in quarters of a unit of [`crate::raster::work`]:
/// most take less than a nanosecond.
mod px_work {
    /// The quarters in a unit.
    pub(super) const QUARTERS: u64 = 4;
    /// The glyph's canvas: made, turned into the bytes of its bitmap and wiped.
    pub(super) const CANVAS: u64 = 24;
    /// One row of a pass, whatever its length.
    pub(super) const ROW: u64 = 16;
    /// A clip's mask: made, filled, counted, intersected with the clip around it and wiped.
    pub(super) const CLIP: u64 = 1;
    /// A paint, for each pixel of the clip's box ...
    pub(super) const PAINT: u64 = 1;
    /// ... and for each that the clip covers, a solid color ([`Shader::px_work`] says what a
    /// gradient costs there).
    ///
    /// [`Shader::px_work`]: super::gradient::Shader::px_work
    pub(super) const SOLID: u64 = 2;
    /// A layer made and wiped ([`composite::px_work`] says what compositing it costs).
    ///
    /// [`composite::px_work`]: super::composite::px_work
    pub(super) const LAYER: u64 = 2;
}

/// The work of one point a path that leaves the canvas is flattened into, and clipped.
const FLATTEN_POINT_WORK: u64 = 20;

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
    /// The glyph's budget; without one (in tests) only [`MAX_PAINT_CALLS`] bounds the drawing.
    work: Option<&'f ColorWork>,
    base: Canvas,
    /// Offscreen layers and the mode each composites onto the one below with.
    layers: Vec<(CompositeMode, Canvas)>,
    /// Clip coverage, each entry already intersected with the ones below it.
    clips: Vec<Clip>,
    /// The coverage of the outlines painted so far, before it was intersected.
    masks: KeptMasks,
    /// Font units to pixels: `font_to_px`, then each pushed transform composed inside it.
    transforms: Vec<Affine>,
    ignored: Ignored,
    /// Something could not be drawn faithfully (see [`ColrRaster::degraded`]).
    degraded: bool,
    /// What the paths are filled in.
    grid: FillGrid,
    /// The room of the last path's commands and, all zeros, of a clip that went, for the next.
    commands: Commands,
    zeros: Vec<u8>,
    /// [`PaintSink`] calls so far (see [`MAX_PAINT_CALLS`]).
    calls: u64,
    /// Which way the paths' shapes are walked.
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
            work: None,
            base: Canvas::new(Area::new(0..width, 0..height)),
            layers: Vec::new(),
            clips: Vec::new(),
            masks: KeptMasks::new(0, 0),
            transforms: vec![font_to_px],
            ignored: Ignored::default(),
            degraded: !usable,
            grid: FillGrid::default(),
            commands: Commands::default(),
            zeros: Vec::new(),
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

    /// How many paints the glyph has, which says whether the coverage of its outlines is kept.
    fn with_paints(mut self, paints: u64) -> Self {
        self.masks = KeptMasks::new(paints, self.base.area().pixels());
        self
    }

    /// The budgets everything drawn from now on is taken from.
    fn with_work(mut self, work: &'f ColorWork) -> Self {
        self.work = Some(work);
        self
    }

    /// Fills the paths in `grid`, which [`ColrRaster::take_grid`] gives back.
    fn with_grid(mut self, grid: FillGrid) -> Self {
        self.grid = grid;
        self
    }

    /// The grid the paths were filled in, once the last was.
    fn take_grid(&mut self) -> FillGrid {
        std::mem::take(&mut self.grid)
    }

    /// Rasterises every path y up, as swash rasterised `COLR` version 0 layers, so their
    /// coverage is swash's. Only for a drawing whose transform is `font_to_px` alone: a version 0
    /// glyph's paint has no transform.
    fn bottom_up(mut self) -> Self {
        self.rows = Rows::BottomUp;
        self
    }

    /// Counts one [`PaintSink`] call; true when the calls or the work are spent, which degrades
    /// the drawing and makes every later call a no-op (the result is thrown away then).
    fn spent(&mut self) -> bool {
        self.calls += 1;
        let spent = self.calls > MAX_PAINT_CALLS || self.work.is_some_and(ColorWork::is_over);
        self.degraded |= spent;
        spent
    }

    /// Takes `units` of work on the canvas's pixels; false, with the drawing degraded, when the
    /// budget has fewer left.
    fn pay(&mut self, units: u64) -> bool {
        let paid = self.work.is_none_or(|work| work.passes.spend(units));
        self.degraded |= !paid;
        paid
    }

    /// Takes a pass over `area` at `px` for each of its pixels, in the measure of [`px_work`].
    fn pay_pass(&mut self, area: Area, px: u64) -> bool {
        self.pay_covered(area, px, 0)
    }

    /// Takes a paint over the current clip, at `px` for each pixel it covers.
    fn pay_paint(&mut self, px: u64) -> bool {
        let area = self.clip_area();
        let all = area.pixels() as u64;
        let covered = self.clips.last().map_or(all, |clip| clip.covered);
        self.pay_covered(area, px_work::PAINT, covered * px)
    }

    /// Takes a pass over `area` at `px` for each of its pixels, and `more`.
    fn pay_covered(&mut self, area: Area, px: u64, more: u64) -> bool {
        let rows = u64::from(area.height()) * px_work::ROW;
        let quarters = area.pixels() as u64 * px + rows + more;
        self.pay(quarters.div_ceil(px_work::QUARTERS))
    }

    /// What is painted on: the top layer, or the glyph's canvas.
    fn target(&mut self) -> &mut Canvas {
        target(&mut self.layers, &mut self.base)
    }

    /// The pixels: premultiplied sRGB RGBA8, row-major, `width * height * 4` bytes (empty for
    /// a no-op canvas). Layers still open are composited first.
    pub(crate) fn finish(mut self) -> Vec<u8> {
        if self.is_empty() {
            return Vec::new();
        }
        while let Some((mode, src)) = self.layers.pop() {
            composite::composite_canvas(mode, &src, self.target());
        }
        // The bitmap takes the room the masks had.
        self.masks = KeptMasks::new(0, 0);
        self.zeros = Vec::new();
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
        // The gradient lives in the font space of this paint: map pixel centres back into it.
        let Some(to_font) = self.current().invert() else {
            return;
        };
        let Some(mut shader) = gradient.shader(to_font) else {
            return;
        };
        if !self.pay_paint(shader.px_work()) {
            return;
        }
        let clip = self.clips.last();
        target(&mut self.layers, &mut self.base).fill(clip, &mut shader);
    }

    /// Whether the drawing may be incomplete or wrong, so the caller should fall back (to the
    /// glyph's plain outline): the canvas was unusable (zero size, over [`MAX_SIDE`], or a
    /// non-finite `font_to_px`), a push was ignored (past [`MAX_DEPTH`] or
    /// [`MAX_STACK_BYTES`], or a non-finite transform), a paint was skipped inside an ignored
    /// push, a color index was not in the palette, an outline was over
    /// [`MAX_OUTLINE_POINTS`] or its working memory, its flattening over
    /// [`MAX_FLATTEN_POINTS`], the glyph's work over its budget, or an outline, clip box or
    /// gradient had non-finite numbers. A gradient
    /// the spec says not to draw (ill-formed or degenerate) is drawn faithfully as nothing and
    /// does not count.
    pub(crate) fn degraded(&self) -> bool {
        self.degraded
    }

    /// Bytes held by the layer and clip stacks.
    pub(crate) fn stack_bytes(&self) -> usize {
        let layers = self.layers.iter().map(|(_, canvas)| canvas.area().pixels());
        let clips = self.clips.iter().map(|clip| clip.area.pixels());
        layers.sum::<usize>() * size_of::<canvas::Pixel>() + clips.sum::<usize>()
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

    /// A builder of a path under the current transform, in the room of the path before it.
    fn path_builder(&mut self) -> PathBuilder {
        let commands = std::mem::take(&mut self.commands);
        PathBuilder::new(self.current(), self.width, self.height).with_room(commands)
    }

    /// The path of `glyph`'s outline under the current transform; empty, and the drawing
    /// degraded, when the outline cannot be kept. Its flattening may make at most
    /// [`MAX_FLATTEN_POINTS`] points, and no more than the budget pays for; they are taken from
    /// it here, and the fill of the path when it is filled.
    fn glyph_path(&mut self, glyph: GlyphId) -> Path {
        let mut builder = self.path_builder();
        let Some(outlines) = self.outlines.as_deref_mut() else {
            return Path::empty();
        };
        let found = outlines.outline(glyph, &mut builder);
        match found {
            OutlineFound::Drawn => {}
            OutlineFound::Absent => return Path::empty(),
            OutlineFound::Refused => {
                self.degraded = true;
                return Path::empty();
            }
        }
        let affordable = self
            .work
            .map_or(u64::MAX, |work| work.outlines.left() / FLATTEN_POINT_WORK);
        let path = builder.finish(MAX_FLATTEN_POINTS.min(affordable as usize));
        self.degraded |= !path.is_usable();
        let flattening = path.flattened() as u64 * FLATTEN_POINT_WORK;
        let paid = self.work.is_none_or(|work| work.outlines.spend(flattening));
        if !paid {
            self.degraded = true;
            return Path::empty();
        }
        path
    }

    /// The box the current clip lets through: the whole canvas when there is none.
    fn clip_area(&self) -> Area {
        let canvas = self.base.area();
        self.clips.last().map_or(canvas, |clip| clip.area)
    }

    /// Pushes a clip of the coverage `path` gives, or of the one kept when it is the outline of
    /// `glyph`: ignored, and the drawing degraded, past the caps or inside an ignored push.
    fn push_clip_path(&mut self, glyph: Option<GlyphId>, path: impl FnOnce(&mut Self) -> Path) {
        if self.is_empty() {
            return;
        }
        if self.suppressed() || !self.fits(self.clips.len(), self.clip_area().pixels()) {
            self.ignored.clips += 1;
            self.degraded = true;
            return;
        }
        let within = self.clip_area();
        let key = glyph.map(|glyph| MaskKey::new(glyph.to_u32(), self.current(), within));
        // Two keys that mix to the same could give a box outside this one: that mask is made.
        let kept = key
            .and_then(|key| self.masks.find(key))
            .filter(|(area, _)| area.within(within) == *area)
            .map(|(area, mask)| {
                let zeros = std::mem::take(&mut self.zeros);
                (area, WipedBytes::copy_in(zeros, mask))
            });
        let (area, mask) = if let Some(kept) = kept {
            self.pay_pass(kept.0, px_work::CLIP);
            kept
        } else {
            self.make_mask(key, within, path)
        };
        self.clips.push(Clip::new(area, mask, self.clips.last()));
    }

    /// The box that `path` can cover of `within` and its coverage there, kept for `key`. Past the
    /// budget it covers nothing: the clip is pushed all the same, as its pop is still to come.
    fn make_mask(
        &mut self,
        key: Option<MaskKey>,
        within: Area,
        path: impl FnOnce(&mut Self) -> Path,
    ) -> (Area, WipedBytes) {
        let path = path(self);
        let area = path.area().within(within);
        if !self.pay_pass(area, px_work::CLIP) {
            return (Area::EMPTY, WipedBytes::zeroed(0));
        }
        let unbounded = Work::new(u64::MAX);
        let work = self.work.map_or(&unbounded, |work| &work.outlines);
        let mask = WipedBytes::zeroed_in(std::mem::take(&mut self.zeros), area.pixels());
        let mask = path.coverage(area, mask, self.height, &mut self.grid, self.rows, work);
        self.commands = path.into_commands();
        let Some(mask) = mask else {
            self.degraded = true;
            return (Area::EMPTY, WipedBytes::zeroed(0));
        };
        if let Some(key) = key.filter(|_| !self.degraded) {
            self.masks.keep(key, area, &mask);
        }
        (area, mask)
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

/// The top of `layers`, or the glyph's canvas `base` when there is none.
fn target<'c>(layers: &'c mut [(CompositeMode, Canvas)], base: &'c mut Canvas) -> &'c mut Canvas {
    layers.last_mut().map_or(base, |(_, canvas)| canvas)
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
        self.push_clip_path(Some(glyph), |raster| raster.glyph_path(glyph));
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
        self.push_clip_path(None, |raster| {
            let path = Path::polygon(&corners, raster.path_builder());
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
        } else if let Some(clip) = self.clips.pop() {
            let zeros = clip.mask.into_zeros();
            if zeros.capacity() > self.zeros.capacity() {
                self.zeros = zeros;
            }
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
            if self.pay_paint(px_work::SOLID) {
                let clip = self.clips.last();
                target(&mut self.layers, &mut self.base).fill_solid(clip, color);
            }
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
        let area = self.clip_area();
        let bytes = area.pixels() * size_of::<canvas::Pixel>();
        if self.suppressed() || !self.fits(self.layers.len(), bytes) {
            self.ignored.layers += 1;
            self.degraded = true;
            return;
        }
        if self.pay_pass(area, px_work::LAYER) {
            self.layers.push((mode, Canvas::new(area)));
        }
    }

    /// Composites the top layer onto the one below (or the canvas) with its mode, over all that
    /// either holds: the clips enclosing the layer are not applied again. Its content was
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
        let changed = composite::changed(mode, &src, self.target());
        if self.pay_pass(changed, composite::px_work(mode)) {
            composite::composite_canvas(mode, &src, self.target());
        }
    }
}

#[cfg(test)]
mod tests;
