//! Draws COLR colour glyphs on the CPU.
//!
//! read-fonts walks a glyph's paint graph, or its version 0 layers, and calls [`ColrRaster`], a
//! [`PaintSink`]. It keeps a premultiplied `f32` canvas and stacks of layers, clip masks and
//! transforms. The sink receives font units (y up), and `font_to_px` maps them to the canvas (y
//! down).
//!
//! Interpolation and compositing are premultiplied sRGB, as in browsers and Skia, although the spec
//! asks for linear light. The text colour (palette index 0xFFFF) is painted as opaque black.
//!
//! Fonts are hostile input. Nesting, memory, points and paint calls have caps, and each glyph has a
//! work budget ([`ColorWork`]) that is charged before a step is done. A push past a cap is ignored
//! together with everything up to its pop. What could not be drawn faithfully sets
//! [`ColrRaster::degraded`].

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

/// The largest canvas side. The colour atlas rejects glyphs of 1024 px or more.
pub(crate) const MAX_SIDE: u32 = 1023;

pub(crate) const MAX_DEPTH: usize = 64;

/// Most bytes of the layer and clip stacks together, without the canvas. A 1023 px glyph fits 4
/// full layers.
pub(crate) const MAX_STACK_BYTES: usize = 64 << 20;

/// Most [`PaintSink`] calls of one drawing. read-fonts makes at most four calls per paint it
/// visits, and two more for a clip box at the root, so a walk within [`budget::MAX_PAINT_VISITS`]
/// stays below it.
pub(crate) const MAX_PAINT_CALLS: u64 = 4 * budget::MAX_PAINT_VISITS + 16;

/// The palette index that means the text colour.
const FOREGROUND_INDEX: u16 = 0xFFFF;

/// Colour glyphs are never tinted with the text colour.
const FOREGROUND: [u8; 4] = [0, 0, 0, 255];

/// A 2D affine transform: `(x, y)` maps to `(a·x + c·y + e, b·x + d·y + f)`.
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

    /// `self` after `inner`: the result applies `inner` first.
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

    /// `None` when the transform is singular or not finite.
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

enum OutlineFound {
    Drawn,
    /// The glyph has no readable outline and covers nothing.
    Absent,
    /// The outline needs too much memory or work.
    Refused,
}

/// Where glyph outlines come from: the font's model ([`glyph::ModelOutlines`]), or synthetic shapes
/// in tests.
trait GlyphOutlines {
    fn outline(&mut self, glyph: GlyphId, sink: &mut dyn PathSink) -> OutlineFound;
}

/// Cost of a step for each pixel it touches, in quarters of a unit of [`crate::raster::work`].
mod px_work {
    pub(super) const QUARTERS: u64 = 4;
    /// The glyph's canvas: created, converted to bytes and wiped.
    pub(super) const CANVAS: u64 = 24;
    /// One row of a pass, whatever its length.
    pub(super) const ROW: u64 = 16;
    /// A clip's mask: created, filled, counted, intersected and wiped.
    pub(super) const CLIP: u64 = 1;
    /// A paint, for each pixel of the clip's box.
    pub(super) const PAINT: u64 = 1;
    /// A solid colour, for each pixel the clip covers. See [`Shader::px_work`] for gradients.
    ///
    /// [`Shader::px_work`]: super::gradient::Shader::px_work
    pub(super) const SOLID: u64 = 2;
    /// A layer created and wiped. See [`composite::px_work`] for compositing it.
    ///
    /// [`composite::px_work`]: super::composite::px_work
    pub(super) const LAYER: u64 = 2;
}

/// The work of one point that a path is flattened into, and clipped.
const FLATTEN_POINT_WORK: u64 = 20;

/// Ignored pushes that still wait for their pops. read-fonts nests pushes and pops across all three
/// stacks, so once a push is ignored, every push until its pop is too.
#[derive(Default)]
struct Ignored {
    layers: usize,
    clips: usize,
    transforms: usize,
}

/// A [`PaintSink`] that draws a COLR paint graph into a premultiplied RGBA canvas. Pass it to
/// `ColorGlyph::paint`, then take the pixels with [`ColrRaster::finish`].
pub(crate) struct ColrRaster<'f> {
    width: u32,
    height: u32,
    palette: &'f [Color],
    outlines: Option<&'f mut (dyn GlyphOutlines + 'f)>,
    /// Without a budget, as in tests, only [`MAX_PAINT_CALLS`] bounds the drawing.
    work: Option<&'f ColorWork>,
    base: Canvas,
    /// Each layer with the mode that composites it onto the one below.
    layers: Vec<(CompositeMode, Canvas)>,
    /// Each clip is already intersected with the ones below it.
    clips: Vec<Clip>,
    /// The coverage of the outlines painted so far, before intersection.
    masks: KeptMasks,
    /// Font units to pixels. The first is `font_to_px`, and each pushed transform is composed into
    /// the one before.
    transforms: Vec<Affine>,
    ignored: Ignored,
    degraded: bool,
    grid: FillGrid,
    /// Reused blocks: the last path's commands, and an all-zero one from a popped clip.
    commands: Commands,
    zeros: Vec<u8>,
    calls: u64,
    rows: Rows,
}

impl<'f> ColrRaster<'f> {
    /// A transparent canvas with no palette and no outlines. `font_to_px` maps font units (y up) to
    /// pixels (y down), so it normally has a negative `d`.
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

    pub(crate) fn with_palette(mut self, palette: &'f [Color]) -> Self {
        self.palette = palette;
        self
    }

    /// Without them every outline is empty.
    fn with_outlines(mut self, outlines: &'f mut (dyn GlyphOutlines + 'f)) -> Self {
        self.outlines = Some(outlines);
        self
    }

    /// The number of the glyph's paints decides whether the coverage of its outlines is kept.
    fn with_paints(mut self, paints: u64) -> Self {
        self.masks = KeptMasks::new(paints, self.base.area().pixels());
        self
    }

    fn with_work(mut self, work: &'f ColorWork) -> Self {
        self.work = Some(work);
        self
    }

    /// The grid to fill paths in. [`ColrRaster::take_grid`] gives it back.
    fn with_grid(mut self, grid: FillGrid) -> Self {
        self.grid = grid;
        self
    }

    fn take_grid(&mut self) -> FillGrid {
        std::mem::take(&mut self.grid)
    }

    /// Rasterises paths y up, which gives the coverage swash gave version 0 layers. Only for a
    /// drawing without transforms, as version 0 glyphs are.
    fn bottom_up(mut self) -> Self {
        self.rows = Rows::BottomUp;
        self
    }

    /// Counts one [`PaintSink`] call. Returns true when the calls or the work are used up. The
    /// drawing is then degraded and every later call does nothing.
    fn spent(&mut self) -> bool {
        self.calls += 1;
        let spent = self.calls > MAX_PAINT_CALLS || self.work.is_some_and(ColorWork::is_over);
        self.degraded |= spent;
        spent
    }

    /// Charges `units` to the pass budget. Returns false, and degrades the drawing, when fewer are
    /// left.
    fn pay(&mut self, units: u64) -> bool {
        let paid = self.work.is_none_or(|work| work.passes.spend(units));
        self.degraded |= !paid;
        paid
    }

    /// Charges a pass over `area` at `px` quarters per pixel ([`px_work`]).
    fn pay_pass(&mut self, area: Area, px: u64) -> bool {
        self.pay_covered(area, px, 0)
    }

    /// Charges a paint over the current clip, at `px` for each pixel it covers.
    fn pay_paint(&mut self, px: u64) -> bool {
        let area = self.clip_area();
        let all = area.pixels() as u64;
        let covered = self.clips.last().map_or(all, |clip| clip.covered);
        self.pay_covered(area, px_work::PAINT, covered * px)
    }

    /// Charges a pass over `area` at `px` for each pixel, plus `more`.
    fn pay_covered(&mut self, area: Area, px: u64, more: u64) -> bool {
        let rows = u64::from(area.height()) * px_work::ROW;
        let quarters = area.pixels() as u64 * px + rows + more;
        self.pay(quarters.div_ceil(px_work::QUARTERS))
    }

    /// The top layer, or the glyph's canvas.
    fn target(&mut self) -> &mut Canvas {
        target(&mut self.layers, &mut self.base)
    }

    /// The pixels as premultiplied sRGB RGBA8, row by row. Empty for an unusable canvas. Open
    /// layers are composited first.
    pub(crate) fn finish(mut self) -> Vec<u8> {
        if self.is_empty() {
            return Vec::new();
        }
        while let Some((mode, src)) = self.layers.pop() {
            composite::composite_canvas(mode, &src, self.target());
        }
        // Frees the masks before the bitmap is allocated.
        self.masks = KeptMasks::new(0, 0);
        self.zeros = Vec::new();
        self.base.to_rgba8()
    }

    pub(crate) fn paint_gradient(&mut self, gradient: &Gradient) {
        if self.is_empty() || self.skip_paint() {
            return;
        }
        if !gradient.is_finite() {
            self.degraded = true;
            return;
        }
        // The gradient is defined in font space, so pixel centres are mapped back into it.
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

    /// Whether the drawing may be incomplete or wrong, so that the caller should fall back to the
    /// plain outline.
    ///
    /// A gradient that the spec says not to draw (ill-formed or degenerate) does not count.
    pub(crate) fn degraded(&self) -> bool {
        self.degraded
    }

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

    /// Whether a paint is inside an ignored push and must be skipped, which degrades the drawing.
    fn skip_paint(&mut self) -> bool {
        let skip = self.suppressed();
        self.degraded |= skip;
        skip
    }

    fn current(&self) -> Affine {
        // Never empty: `font_to_px` is never popped.
        self.transforms.last().copied().unwrap_or(Affine::IDENTITY)
    }

    /// Whether one more entry of `bytes` fits a stack of `depth` entries and the memory cap.
    fn fits(&self, depth: usize, bytes: usize) -> bool {
        depth < MAX_DEPTH && self.stack_bytes() + bytes <= MAX_STACK_BYTES
    }

    /// The premultiplied colour `index` of the palette with `alpha` applied. `None` when the
    /// palette has no such entry.
    fn color(&self, index: u16, alpha: f32) -> Option<canvas::Pixel> {
        let [r, g, b, a] = if index == FOREGROUND_INDEX {
            FOREGROUND
        } else {
            let c = self.palette.get(usize::from(index))?;
            [c.red, c.green, c.blue, c.alpha]
        };
        // The cast saturates: NaN and negative alphas give 0, large ones 255.
        let a = ((f32::from(a) / 255.0) * alpha * 255.0) as u8;
        Some(canvas::premultiply([r, g, b, a]))
    }

    fn path_builder(&mut self) -> PathBuilder {
        let commands = std::mem::take(&mut self.commands);
        PathBuilder::new(self.current(), self.width, self.height).with_room(commands)
    }

    /// The outline of `glyph` under the current transform. Empty, with the drawing degraded, when
    /// it is over a limit. The flattening is charged here, the fill later.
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

    /// The box of the current clip, or the whole canvas.
    fn clip_area(&self) -> Area {
        let canvas = self.base.area();
        self.clips.last().map_or(canvas, |clip| clip.area)
    }

    /// Pushes the clip that `path` covers, or the mask kept for `glyph`. The push is ignored, and
    /// the drawing degraded, past the caps or inside an ignored push.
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
        // A colliding key could give a box outside this one. That mask is made instead.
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

    /// The box within `within` that `path` can cover, and its coverage there. Past the budget it
    /// covers nothing. The clip is pushed all the same, because its pop is still to come.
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

    /// `None` when a stop's colour is not in the palette, and for a solid.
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

/// The top of `layers`, or `base` when there is none.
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

    /// Intersects the clip with the glyph's outline. A glyph without one gives an empty clip.
    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        if self.spent() {
            return;
        }
        self.push_clip_path(Some(glyph), |raster| raster.glyph_path(glyph));
    }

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

    /// Composites the top layer onto the one below. The clips around the layer are not applied
    /// again: its content was clipped when painted, and clipping twice would square the coverage of
    /// antialiased edges. This is exact for SrcOver, Src, Dest and the blend modes. The other modes
    /// can differ from compositing within the clip by a one-pixel fringe along its edge.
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
