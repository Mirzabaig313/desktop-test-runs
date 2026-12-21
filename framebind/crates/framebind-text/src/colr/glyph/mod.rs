//! One `COLR` glyph at a pixel size: its pixel box, then its paint graph drawn by
//! [`ColrRaster`] into a bitmap placed like any other glyph bitmap.
//!
//! Bounds: a paint graph's `ClipList` box when the font has one (every Noto COLRv1 glyph
//! does), else a first, cheap pass over the paint graph that only unions the control boxes of
//! the outlines it refers to (each box's corners mapped through the transform current at that
//! point). Either is scaled to pixels, y-flipped, rounded outward and padded by 1 px, so
//! antialiased edges are never cut off. Version 0 layers are never clipped, so their box is
//! always the bounds pass's, placed as swash placed them ([`Placement::of_layers`]). The pass
//! runs only on a glyph within the paint budget, and stops at [`MAX_PAINT_CALLS`] calls as the
//! painting does.
//!
//! Every outline, in that pass and in the painting, is drawn by read-fonts at the font's
//! location, with the working memory the painter keeps ([`OutlineScratch::memory`], at most
//! [`MAX_OUTLINE_MEMORY_BYTES`]): a paint graph's in font units, mapped through its
//! transforms; version 0 layers', which no transform moves, at the pixel size, in 26.6 fixed
//! point as swash drew them.
//!
//! [`MAX_OUTLINE_MEMORY_BYTES`]: crate::raster::outline::MAX_OUTLINE_MEMORY_BYTES

use std::fmt;

use read_fonts::model::glyph::color::{Brush, ColorGlyph, ColorVersion, CompositeMode, PaintSink};
use read_fonts::model::glyph::outline::{
    ControlBoundsSink, DrawMemory, DrawOptions, OutlineGlyphs, OutlineSource, PathSink,
};
use read_fonts::model::{self, glyph::color::Color};
use read_fonts::types::{BoundingBox, GlyphId, Matrix};
use read_fonts::{ReadError, TableProvider};

use super::budget::Root;
use super::{
    Affine, ColrRaster, GlyphOutlines, MAX_DEPTH, MAX_PAINT_CALLS, MAX_SIDE, OutlineFound,
};
use crate::font::Detached;
use crate::raster::outline::OutlineScratch;

/// The palette color glyphs are drawn with.
const PALETTE: u32 = 0;

/// The most paint visits times canvas pixels one glyph may cost (256 Mi): a 48 px emoji may
/// visit its whole budget of paints, a 600 px one about 700.
const MAX_PAINT_PIXELS: u64 = 256 << 20;

/// Padding around the bounds of a paint graph, in pixels.
const PAD: f32 = 1.0;

/// How a glyph's `COLR` records are found. Each paints a glyph from its version 1 paint graph
/// where it has one that reads, else from its version 0 layers (read-fonts' choice), so a font
/// that has both versions paints each glyph from the version it gives that glyph. They differ
/// in what a glyph without a usable record gives.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Records {
    /// A `ColrV1` font's glyphs: a record whose paint does not read is a broken color glyph.
    Graph,
    /// The glyphs of a `Layers` font, and the second source of a `Bitmap` font, which may have
    /// no `COLR` or no `CPAL`: a glyph with no record that reads is a plain one, drawn from its
    /// outline.
    Layers,
}

/// The outcome of drawing one glyph from the `COLR` table. Its `Debug` prints a drawn glyph's
/// size and byte length, never its pixels or its offsets from the pen.
pub(crate) enum ColrGlyph {
    /// The glyph has no `COLR` paint record (a space, a plain digit): draw its outline.
    NotColor,
    /// Premultiplied sRGB RGBA8, `w * h * 4` bytes, `left` pixels right of the pen and `top`
    /// pixels above the baseline.
    Drawn {
        w: u32,
        h: u32,
        left: i32,
        top: i32,
        rgba: Vec<u8>,
    },
    /// Its box is over [`MAX_SIDE`] pixels on a side; nothing was allocated for it.
    TooBig,
    /// A version 0 glyph whose layers cover no pixel box (no layer, or layers with no outline
    /// point): drawn blank, as swash drew it.
    Blank,
    /// It has a paint record but could not be drawn faithfully (the table is unreadable, the
    /// graph is broken, degraded, over the paint budget or stopped by read-fonts with an
    /// error, or it painted nothing): fall back to the outline.
    Failed,
}

impl Detached for ColrGlyph {}

impl fmt::Debug for ColrGlyph {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ColrGlyph::NotColor => f.write_str("NotColor"),
            ColrGlyph::Drawn { w, h, rgba, .. } => f
                .debug_struct("Drawn")
                .field("w", w)
                .field("h", h)
                .field("len", &rgba.len())
                .finish_non_exhaustive(),
            ColrGlyph::TooBig => f.write_str("TooBig"),
            ColrGlyph::Blank => f.write_str("Blank"),
            ColrGlyph::Failed => f.write_str("Failed"),
        }
    }
}

/// The most outline points one colour glyph may spend, its bounds pass and its painting
/// together: every point its outlines draw (kept or not) and every point their flattening
/// makes. The largest glyph of Noto Color Emoji (version 2.051) spends 77,042. Past it, no
/// outline is drawn or kept: the drawing is degraded, and the glyph falls back to its outline.
pub(crate) const MAX_COLOR_GLYPH_POINTS: usize = 1 << 20;

/// The most `CFF`, `CFF2`, Type 1 or `VARC` outlines one colour glyph draws, its bounds pass and
/// its painting together. read-fonts bounds such an outline only by a million charstring
/// operations, which need not draw a point: about 1.8 ms each on an Apple silicon Mac in a
/// release build, so a hostile glyph stops near 43 ms. A version 0 glyph draws each layer
/// twice, so up to 12 such layers draw in colour. Past it, the outline is not drawn, the
/// drawing is degraded, and the glyph falls back to its outline.
pub(crate) const MAX_CHARSTRING_OUTLINES: usize = 24;

/// A font model's outlines, drawn at the model's location in font units (or at `ppem` pixels
/// per em when set), with the working memory `scratch` keeps, and the colour glyph's outline
/// budget ([`MAX_COLOR_GLYPH_POINTS`]).
pub(super) struct ModelOutlines<'a> {
    glyphs: OutlineGlyphs<'a>,
    scratch: &'a mut OutlineScratch,
    ppem: Option<f32>,
    /// The point budget spent so far.
    spent: usize,
    /// The outlines of a source other than `glyf` drawn so far.
    charstrings: usize,
    /// The outlines asked for, drawn or not.
    #[cfg(test)]
    pub(super) asked: usize,
}

impl<'a> ModelOutlines<'a> {
    pub(super) fn new(font: &'a model::Font, scratch: &'a mut OutlineScratch) -> Self {
        ModelOutlines {
            glyphs: font.outline_glyphs(),
            scratch,
            ppem: None,
            spent: 0,
            charstrings: 0,
            #[cfg(test)]
            asked: 0,
        }
    }
}

impl GlyphOutlines for ModelOutlines<'_> {
    fn outline(&mut self, glyph: GlyphId, sink: &mut dyn PathSink) -> OutlineFound {
        #[cfg(test)]
        {
            self.asked += 1;
        }
        if self.spent >= MAX_COLOR_GLYPH_POINTS {
            return OutlineFound::Refused;
        }
        let Some(outline) = self.glyphs.get(glyph) else {
            return OutlineFound::Absent;
        };
        if outline.source() != OutlineSource::Glyf {
            if self.charstrings >= MAX_CHARSTRING_OUTLINES {
                return OutlineFound::Refused;
            }
            self.charstrings += 1;
        }
        // An outline that needs more memory than the bound is not drawn, and nothing is grown
        // for it.
        let Some(memory) = self.scratch.memory(outline.required_memory_size()) else {
            return OutlineFound::Refused;
        };
        let mut counted = Counted { sink, points: 0 };
        let options = DrawOptions::new().with_ppem(self.ppem);
        let drawn = outline.draw(&options, DrawMemory::from(memory), &mut counted);
        self.spend(counted.points);
        if self.spent > MAX_COLOR_GLYPH_POINTS {
            return OutlineFound::Refused;
        }
        match drawn {
            Ok(_) => OutlineFound::Drawn,
            Err(_) => OutlineFound::Absent,
        }
    }

    fn points_left(&self) -> usize {
        MAX_COLOR_GLYPH_POINTS.saturating_sub(self.spent)
    }

    fn spend(&mut self, points: usize) {
        self.spent = self.spent.saturating_add(points);
    }
}

/// A sink that counts the points it passes on.
struct Counted<'s> {
    sink: &'s mut dyn PathSink,
    points: usize,
}

impl PathSink for Counted<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.points += 1;
        self.sink.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.points += 1;
        self.sink.line_to(x, y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.points += 2;
        self.sink.quad_to(cx0, cy0, x, y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.points += 3;
        self.sink.curve_to(cx0, cy0, cx1, cy1, x, y);
    }

    fn close(&mut self) {
        self.sink.close();
    }
}

/// The raw bytes of `font`'s `COLR` table, which the paint budget reads.
pub(super) fn colr_bytes(font: &model::Font) -> Option<&[u8]> {
    let colr = font.tables().colr().ok()?;
    Some(colr.offset_data().as_bytes())
}

/// Draws `glyph` of `font` (the font at the weight drawn: read-fonts takes the variation from
/// it) from `records` at `px` pixels per em with palette 0 and a black foreground, its outlines
/// drawn with the working memory of `scratch`.
pub(crate) fn draw(
    font: &model::Font,
    glyph: u16,
    px: f32,
    scratch: &mut OutlineScratch,
    records: Records,
) -> ColrGlyph {
    let (color, raw) = match find(font, glyph, records) {
        Ok(found) => found,
        Err(outcome) => return outcome,
    };
    let root = match color.version() {
        ColorVersion::V1 => Root::Graph,
        ColorVersion::V0 => Root::Layers,
    };
    // A clip list the table names but that does not read: a paint graph's box is not known.
    // read-fonts clips no version 0 glyph, so its layers never read the list.
    if matches!(root, Root::Graph)
        && font
            .tables()
            .colr()
            .is_ok_and(|colr| matches!(colr.clip_list(), Some(Err(_))))
    {
        return ColrGlyph::Failed;
    }
    // Both walks below (the bounds pass and the painting) would visit a shared-subtree bomb
    // exponentially often, or decode every layer of a base record of 65,535, and nothing can
    // stop them once started.
    let Some(visits) = super::budget::visits(raw, glyph, root) else {
        return ColrGlyph::Failed;
    };
    let mut scale = px / f32::from(font.units_per_em());
    if !(scale.is_finite() && scale > 0.0) {
        return ColrGlyph::Failed;
    }
    let mut outlines = ModelOutlines::new(font, scratch);
    // Layers are drawn at the pixel size (see the module docs), so their pixels are their
    // units.
    if matches!(root, Root::Layers) {
        outlines.ppem = Some(px);
        scale = 1.0;
    }
    let placed = match place(&color, scale, &mut outlines) {
        Ok(placed) => placed,
        Err(outcome) => return outcome,
    };
    if placed.w > MAX_SIDE || placed.h > MAX_SIDE {
        return ColrGlyph::TooBig;
    }
    // A paint can cost a pass over every pixel: a graph within the visit budget can still be
    // too slow on a large canvas.
    if visits.saturating_mul(u64::from(placed.w) * u64::from(placed.h)) > MAX_PAINT_PIXELS {
        return ColrGlyph::Failed;
    }
    let palette = font.palettes().get(PALETTE).map_or(&[][..], |p| p.colors());
    paint(&color, &placed, scale, palette, &mut outlines)
}

/// The color glyph read-fonts paints for `glyph` from `records`, with the raw `COLR` table the
/// paint budget reads, or the outcome when there is none.
fn find(
    font: &model::Font,
    glyph: u16,
    records: Records,
) -> Result<(ColorGlyph<'_>, &[u8]), ColrGlyph> {
    let id = GlyphId::new(u32::from(glyph));
    let glyphs = font.color_glyphs();
    match records {
        Records::Graph => {
            let raw = colr_bytes(font)
                .filter(|_| !glyphs.is_empty())
                .ok_or(ColrGlyph::Failed)?;
            let Some(color) = glyphs.get(id) else {
                // read-fonts finds no glyph where the record's paint does not read: a record
                // that leads nowhere is a broken color glyph, not a plain one.
                return Err(if super::budget::has_record(raw, glyph) {
                    ColrGlyph::Failed
                } else {
                    ColrGlyph::NotColor
                });
            };
            Ok((color, raw))
        }
        Records::Layers => {
            // `COLR` glyphs are drawn only from a font with a `COLR` and a `CPAL`, as swash drew
            // them: a strike font may have neither, and its glyphs then go on to their outlines.
            let no_cpal = matches!(font.tables().cpal(), Err(ReadError::TableIsMissing(_)));
            let raw = colr_bytes(font)
                .filter(|_| !no_cpal)
                .ok_or(ColrGlyph::NotColor)?;
            let color = glyphs.get(id).ok_or(ColrGlyph::NotColor)?;
            Ok((color, raw))
        }
    }
}

/// The pixel box `color` is painted into, or the outcome when there is none: a paint graph's
/// clip box, else the bounds pass's, rounded out and padded; version 0 layers' bounds as swash
/// placed them, and [`ColrGlyph::Blank`] when they cover no pixel box.
fn place(
    color: &ColorGlyph<'_>,
    scale: f32,
    outlines: &mut ModelOutlines<'_>,
) -> Result<Placement, ColrGlyph> {
    if color.version() == ColorVersion::V1 {
        return color
            .clip_box()
            .or_else(|| painted_bounds(color, outlines, false).ok().flatten())
            .and_then(|b| Placement::new(b, scale))
            .ok_or(ColrGlyph::Failed);
    }
    let bounds = painted_bounds(color, outlines, true)
        .map_err(|Stopped| ColrGlyph::Failed)?
        .ok_or(ColrGlyph::Blank)?;
    match Placement::of_layers(bounds, scale) {
        Some(placed) if placed.w == 0 || placed.h == 0 => Err(ColrGlyph::Blank),
        Some(placed) => Ok(placed),
        None => Err(ColrGlyph::Failed),
    }
}

/// Paints `color` into a canvas of `placed`'s size at `scale` pixels per unit.
fn paint(
    color: &ColorGlyph<'_>,
    placed: &Placement,
    scale: f32,
    palette: &[Color],
    outlines: &mut ModelOutlines<'_>,
) -> ColrGlyph {
    let to_px = Affine {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: -scale,
        e: -placed.left as f32,
        f: placed.top as f32,
    };
    let mut raster = ColrRaster::new(placed.w, placed.h, to_px)
        .with_palette(palette)
        .with_outlines(outlines);
    if color.version() == ColorVersion::V0 {
        raster = raster.bottom_up();
    }
    // read-fonts stops at its node and depth limits, at a cycle and at a paint it cannot
    // read, with an error: what was painted until then is not the glyph.
    if color.paint(&mut raster).is_err() || raster.degraded() {
        return ColrGlyph::Failed;
    }
    let rgba = raster.finish();
    // A paint graph that painted nothing at all is broken, not empty by design. Version 0
    // layers in see-through colors are drawn as they are, as swash drew them.
    let transparent = || rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
    if rgba.is_empty() || (color.version() == ColorVersion::V1 && transparent()) {
        return ColrGlyph::Failed;
    }
    ColrGlyph::Drawn {
        w: placed.w,
        h: placed.h,
        left: placed.left,
        top: placed.top,
        rgba,
    }
}

/// A pixel box relative to the pen: `left` right of it, `top` above the baseline. Its `Debug`
/// prints the size only.
#[derive(PartialEq)]
struct Placement {
    w: u32,
    h: u32,
    left: i32,
    top: i32,
}

impl fmt::Debug for Placement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Placement")
            .field("w", &self.w)
            .field("h", &self.h)
            .finish_non_exhaustive()
    }
}

impl Placement {
    /// `bounds` in font units (y up) at `scale` pixels per unit, rounded outward and padded.
    /// `None` when it is empty or not finite.
    fn new(bounds: BoundingBox<f32>, scale: f32) -> Option<Placement> {
        let left = (bounds.x_min * scale).floor() - PAD;
        let right = (bounds.x_max * scale).ceil() + PAD;
        let top = (bounds.y_max * scale).ceil() + PAD;
        let bottom = (bounds.y_min * scale).floor() - PAD;
        let (w, h) = (right - left, top - bottom);
        if ![left, right, top, bottom].into_iter().all(sane) || w <= 2.0 * PAD || h <= 2.0 * PAD {
            return None;
        }
        Some(Placement {
            w: w as u32,
            h: h as u32,
            left: left as i32,
            top: top as i32,
        })
    }

    /// `bounds` (y up) at `scale` pixels per unit (1 for layers drawn at the pixel size), as
    /// swash placed `COLR` version 0 layers: the left rounded down, the bottom rounded up, and
    /// the width and height of the scaled bounds rounded up, with no padding, so up to just
    /// under 1 px of ink past the right or the bottom edge is cut. `None` when it is not
    /// finite.
    fn of_layers(bounds: BoundingBox<f32>, scale: f32) -> Option<Placement> {
        let (left, right) = (bounds.x_min * scale, bounds.x_max * scale);
        let (bottom, top) = (bounds.y_min * scale, bounds.y_max * scale);
        if ![left, right, top, bottom].into_iter().all(sane) {
            return None;
        }
        let (w, h) = ((right - left).ceil(), (top - bottom).ceil());
        Some(Placement {
            w: w as u32,
            h: h as u32,
            left: left.floor() as i32,
            top: (h + bottom.ceil()) as i32,
        })
    }
}

/// The bounds pass stopped: read-fonts stopped its walk with an error, the walk made more
/// than [`MAX_PAINT_CALLS`] calls, an outline was refused (it needs more working memory than
/// the painter grants, or the glyph's outline budget is spent), so the box is not known, or a
/// layer has no outline where that stops it.
#[derive(Debug)]
struct Stopped;

/// Whether a pixel coordinate of a glyph's box is finite and within 10^7: past that the box is
/// not a glyph anyone draws, and the bound keeps the casts to integers exact.
fn sane(v: f32) -> bool {
    v.is_finite() && v.abs() < 1e7
}

/// The union of the control boxes of the outlines `color`'s paint graph uses, in the units the
/// outlines are drawn in (`None` when it uses none, or none of them has a point). With
/// `layers`, a glyph with no outline stops the pass: swash drew no version 0 glyph with such a
/// layer, and drew its plain outline instead.
fn painted_bounds(
    color: &ColorGlyph<'_>,
    outlines: &mut ModelOutlines<'_>,
    layers: bool,
) -> Result<Option<BoundingBox<f32>>, Stopped> {
    let mut pass = Bounds {
        outlines,
        transforms: vec![Affine::IDENTITY],
        ignored: 0,
        union: None,
        calls: 0,
        refused: false,
        absent: false,
    };
    color.paint(&mut pass).map_err(|_| Stopped)?;
    if pass.calls > MAX_PAINT_CALLS || pass.refused || (layers && pass.absent) {
        return Err(Stopped);
    }
    Ok(pass.union)
}

/// A [`PaintSink`] that paints nothing and only collects outline bounds.
struct Bounds<'o, 'a> {
    outlines: &'o mut ModelOutlines<'a>,
    transforms: Vec<Affine>,
    /// Transforms past [`MAX_DEPTH`], still waiting for their pops.
    ignored: usize,
    union: Option<BoundingBox<f32>>,
    /// [`PaintSink`] calls so far; past [`MAX_PAINT_CALLS`] every call is a no-op.
    calls: u64,
    /// An outline was refused.
    refused: bool,
    /// A glyph had no outline.
    absent: bool,
}

impl Bounds<'_, '_> {
    /// Counts one call; true when the budget is spent.
    fn spent(&mut self) -> bool {
        self.calls = self.calls.saturating_add(1);
        self.calls > MAX_PAINT_CALLS
    }

    fn add(&mut self, x: f32, y: f32) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let u = self.union.get_or_insert(BoundingBox {
            x_min: x,
            y_min: y,
            x_max: x,
            y_max: y,
        });
        u.x_min = u.x_min.min(x);
        u.y_min = u.y_min.min(y);
        u.x_max = u.x_max.max(x);
        u.y_max = u.y_max.max(y);
    }
}

impl PaintSink for Bounds<'_, '_> {
    fn push_transform(&mut self, transform: Matrix<f32>) {
        if self.spent() {
            return;
        }
        if self.ignored > 0 || self.transforms.len() > MAX_DEPTH {
            self.ignored += 1;
            return;
        }
        let current = self.transforms.last().copied().unwrap_or(Affine::IDENTITY);
        self.transforms
            .push(current.compose(Affine::from(transform)));
    }

    fn pop_transform(&mut self) {
        if self.spent() {
            return;
        }
        if self.ignored > 0 {
            self.ignored -= 1;
        } else if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        if self.spent() {
            return;
        }
        let mut sink = ControlBoundsSink::new();
        let found = self.outlines.outline(glyph, &mut sink);
        self.refused |= matches!(found, OutlineFound::Refused);
        self.absent |= matches!(found, OutlineFound::Absent);
        let Some(b) = sink
            .bounding_box()
            .filter(|_| matches!(found, OutlineFound::Drawn))
        else {
            return;
        };
        let t = self.transforms.last().copied().unwrap_or(Affine::IDENTITY);
        for (x, y) in [
            (b.x_min, b.y_min),
            (b.x_max, b.y_min),
            (b.x_max, b.y_max),
            (b.x_min, b.y_max),
        ] {
            let (px, py) = t.apply(x, y);
            self.add(px, py);
        }
    }

    fn push_clip_box(&mut self, _: BoundingBox<f32>) {
        self.spent();
    }

    fn pop_clip(&mut self) {
        self.spent();
    }

    fn fill(&mut self, _: Brush<'_>) {
        self.spent();
    }

    fn push_layer(&mut self, _: CompositeMode) {
        self.spent();
    }

    fn pop_layer(&mut self) {
        self.spent();
    }
}

#[cfg(test)]
mod tests;
