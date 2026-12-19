//! Glyph outlines to grey coverage, as swash 0.2.10 drew them: read-fonts draws the unhinted
//! outline at the pixel size into lists the painter keeps, synthetic bold moves its edges
//! ([`super::embolden`]), and zeno fills it (non-zero winding, origin at the bottom left,
//! shifted by the sub-pixel offset) into one byte of linear area coverage per pixel, with no
//! gamma, contrast or stem darkening, placed by zeno's own bounds.
//!
//! Outlines come from font data, which is hostile input: the control box of the points zeno
//! is given is held to the grey atlas's side before zeno sees one (zeno converts each point to
//! 24.8 fixed point with an unchecked cast and multiplies edge lengths in `i32`; see
//! `colr/path/mod.rs`, `MARGIN`), a non-finite point leaves the glyph blank, read-fonts'
//! working memory is held to [`MAX_OUTLINE_MEMORY_BYTES`] before any of it is grown, and the
//! kept lists to [`MAX_OUTLINE_POINTS`] points.

use read_fonts::model;
use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use read_fonts::types::GlyphId;
use zeno::{Format, Mask, Origin, Point, Scratch, Vector, Verb};

use super::embolden::embolden;
use crate::atlas::Bitmap;
use crate::font::Detached;
use crate::wrap::{reserve_wiped, wipe_vec};

/// The most working memory read-fonts may ask for to draw one outline, in bytes. A `glyf`
/// outline at read-fonts' own bound of 65,536 points (`read_fonts::limits::MAX_OUTLINE_POINTS`)
/// with its variation deltas needs about 2.3 MB; read-fonts does not bound the contours of a
/// composite, so a composite of a glyph with thousands of empty contours can ask for far more.
/// Such an outline is not drawn, and no memory is grown for it.
pub(crate) const MAX_OUTLINE_MEMORY_BYTES: usize = 4 << 20;

/// The most points the pen keeps for one outline, the same number as read-fonts' bound on a
/// `glyf` outline (`read_fonts::limits::MAX_OUTLINE_POINTS`). A `CFF` charstring has no such
/// bound: read-fonts stops it only after a million operations, nearly a million points. The
/// pen keeps at most twice as many verbs (a contour's `Close` adds no point). An outline past
/// either is not drawn: the glyph is blank, and the lists hold no more than the bound.
pub(crate) const MAX_OUTLINE_POINTS: usize = 65_536;

/// What the painter keeps between glyphs to draw outlines: the outline's points and verbs,
/// read-fonts' working memory and zeno's scratch. Each only grows, to what the largest glyph
/// drawn needed (the memory at most to [`MAX_OUTLINE_MEMORY_BYTES`], the lists to
/// [`MAX_OUTLINE_POINTS`]), until [`OutlineScratch::wipe`]. No `Debug`: it holds a glyph's
/// shape.
#[derive(Default)]
pub(crate) struct OutlineScratch {
    points: Vec<Point>,
    verbs: Vec<Verb>,
    /// Whether the outline drawn last had more points or verbs than the pen keeps.
    overflowed: bool,
    memory: Vec<u8>,
    zeno: Scratch,
}

impl OutlineScratch {
    /// A pen that starts a new outline in the kept lists, for tests that draw an outline of
    /// their own.
    #[cfg(test)]
    pub(super) fn pen(&mut self) -> Pen<'_> {
        start(&mut self.points, &mut self.verbs, &mut self.overflowed)
    }

    /// The first `size` bytes of read-fonts' working memory, grown to them if it is shorter;
    /// `None` past [`MAX_OUTLINE_MEMORY_BYTES`].
    pub(crate) fn memory(&mut self, size: usize) -> Option<&mut [u8]> {
        grown(&mut self.memory, size)
    }

    /// Overwrites the kept points, verbs and working memory, spare room included, and frees
    /// them: they hold the last glyph's outline, which tells which glyph, and so which text, was
    /// drawn. zeno's scratch keeps the cells of the last shape it filled in lists that no call
    /// overwrites, so it is replaced and the old one's blocks go back to the allocator.
    pub(crate) fn wipe(&mut self) {
        wipe_list(&mut self.points, Point::ZERO);
        wipe_list(&mut self.verbs, Verb::Close);
        wipe_list(&mut self.memory, 0);
        self.points = Vec::new();
        self.verbs = Vec::new();
        self.memory = Vec::new();
        self.overflowed = false;
        self.zeno = renewed_scratch();
    }

    /// The bytes of working memory kept.
    #[cfg(test)]
    pub(crate) fn memory_len(&self) -> usize {
        self.memory.len()
    }

    /// The bytes the points, verbs and working memory hold, spare room included.
    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        self.points.capacity() * std::mem::size_of::<Point>()
            + self.verbs.capacity() * std::mem::size_of::<Verb>()
            + self.memory.capacity()
    }
}

/// Overwrites every slot of `values`, spare room included, with `zero` ([`wipe_vec`], the one
/// way the text crate wipes a list) and leaves it empty. zeno's `Point`, `Verb` and `Command`
/// have no `zeroize` support, and this crate can add none (neither the trait nor the types are
/// ours). Counted in bytes for `crate::atlas::wiped_by`, which pins the outline lists.
pub(crate) fn wipe_list<T: Copy>(values: &mut Vec<T>, zero: T) {
    #[cfg(test)]
    crate::atlas::count_wiped(values.capacity() * std::mem::size_of::<T>());
    wipe_vec(values, zero);
    values.clear();
}

/// A scratch of zeno's with nothing in it. zeno keeps the cells and rows of the last shape it
/// filled in private lists that no call overwrites, so [`OutlineScratch::wipe`] replaces the
/// whole value and the old one's blocks go back to the allocator.
fn renewed_scratch() -> Scratch {
    #[cfg(test)]
    ZENO_RENEWALS.with(|n| n.set(n.get() + 1));
    Scratch::new()
}

#[cfg(test)]
thread_local! {
    /// How many times this thread replaced a zeno scratch.
    static ZENO_RENEWALS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The zeno scratches this thread replaced.
#[cfg(test)]
pub(crate) fn zeno_renewals() -> u64 {
    ZENO_RENEWALS.with(std::cell::Cell::get)
}

/// A pen over emptied lists.
fn start<'a>(
    points: &'a mut Vec<Point>,
    verbs: &'a mut Vec<Verb>,
    overflowed: &'a mut bool,
) -> Pen<'a> {
    points.clear();
    verbs.clear();
    *overflowed = false;
    Pen {
        points,
        verbs,
        overflowed,
    }
}

/// The first `size` bytes of `memory`, grown to them if it is shorter; `None`, with nothing
/// grown, past [`MAX_OUTLINE_MEMORY_BYTES`].
fn grown(memory: &mut Vec<u8>, size: usize) -> Option<&mut [u8]> {
    if size > MAX_OUTLINE_MEMORY_BYTES {
        return None;
    }
    // The block that is outgrown holds the last glyph's working data: it is zeroed before
    // `resize` frees it for a larger one. What read-fonts is handed is zero, as it was new.
    if memory.capacity() > 0 && size > memory.capacity() {
        wipe_vec(memory, 0);
    }
    if memory.len() < size {
        memory.resize(size, 0);
    }
    Some(&mut memory[..size])
}

/// How one outline is drawn: at `px` per em, shifted right by `offset_px` (the sub-pixel
/// bucket), emboldened by `embolden_px` on each edge, and refused when its control box does
/// not fit `max_side_px`, the grey atlas's largest side.
#[derive(Clone, Copy)]
pub(super) struct OutlineSettings {
    pub px: f32,
    pub offset_px: f32,
    pub embolden_px: f32,
    pub max_side_px: u32,
}

/// What drawing an outline gave.
pub(super) enum Drawn {
    /// One byte of coverage per pixel.
    Coverage(Bitmap),
    /// Nothing to draw: no contour, a point that is not finite, more points or verbs than
    /// [`MAX_OUTLINE_POINTS`] allows, or no pixel covered.
    Blank,
    /// Its control box does not fit the grey atlas: no bitmap was made.
    TooBig,
    /// The font has no outline for the glyph, read-fonts could not draw it, or it needs more
    /// working memory than [`MAX_OUTLINE_MEMORY_BYTES`].
    NoOutline,
}

impl Detached for Drawn {}

/// `glyph` of `font` (the font at the weight drawn: read-fonts takes the variation from it)
/// drawn as `settings` say, through the kept `scratch`.
pub(super) fn draw(
    font: &model::Font,
    glyph: u16,
    settings: OutlineSettings,
    scratch: &mut OutlineScratch,
) -> Drawn {
    let Some(outline) = font.outline_glyphs().get(GlyphId::new(u32::from(glyph))) else {
        return Drawn::NoOutline;
    };
    // A glyph at its pixel size: read-fonts scales a `glyf` outline in 26.6 fixed point, as
    // the outline swash 0.2.10 drew (skrifa 0.44's `DrawSettings` with a size) was scaled.
    let options = DrawOptions::new().with_ppem(Some(settings.px));
    let size = outline.required_memory_size();
    let OutlineScratch {
        points,
        verbs,
        overflowed,
        memory,
        ..
    } = scratch;
    let Some(memory) = grown(memory, size) else {
        return Drawn::NoOutline;
    };
    let mut pen = start(points, verbs, overflowed);
    let drawn = outline.draw(&options, DrawMemory::from(memory), &mut pen);
    if drawn.is_err() {
        return Drawn::NoOutline;
    }
    fill(scratch, settings)
}

/// Fills the outline drawn last through [`OutlineScratch::pen`], as [`draw`] does once
/// read-fonts has drawn it.
pub(super) fn fill(scratch: &mut OutlineScratch, settings: OutlineSettings) -> Drawn {
    let OutlineScratch {
        points,
        verbs,
        overflowed,
        zeno,
        ..
    } = scratch;
    if *overflowed {
        return Drawn::Blank;
    }
    // swash closed a contour the outline left open.
    if verbs.last().is_some_and(|v| *v != Verb::Close) {
        reserve_wiped(verbs, 1, Verb::Close);
        verbs.push(Verb::Close);
    }
    if points.is_empty() {
        return Drawn::Blank;
    }
    if settings.embolden_px != 0.0 {
        embolden(points, verbs, settings.embolden_px, settings.embolden_px);
    }
    // The points zeno is given, after emboldening (which turns points too far apart for an
    // `f32` into NaN): none may be anything but finite.
    let Some((min, max)) = control_box(points) else {
        return Drawn::Blank;
    };
    // zeno's bitmap runs from the floor of the box's left and bottom to the ceiling of its
    // right and top, after the offset: at most 2 px wider and taller than the box.
    let side = settings.max_side_px as f32;
    if !(max.x - min.x + 2.0 < side && max.y - min.y + 2.0 < side) {
        return Drawn::TooBig;
    }
    let offset = Vector::new(settings.offset_px, 0.0);
    #[cfg(test)]
    ZENO_FILLS.with(|n| n.set(n.get() + 1));
    let mut data = Vec::new();
    let placement = Mask::with_scratch((&points[..], &verbs[..]), zeno)
        .format(Format::Alpha)
        .origin(Origin::BottomLeft)
        .offset(offset)
        .render_offset(offset)
        .inspect(|format, w, h| data.resize(format.buffer_size(w, h), 0))
        .render_into(&mut data, None);
    if placement.width == 0 || placement.height == 0 {
        return Drawn::Blank;
    }
    Drawn::Coverage(Bitmap {
        w: placement.width,
        h: placement.height,
        left: placement.left,
        top: placement.top,
        data,
    })
}

#[cfg(test)]
thread_local! {
    /// How many outlines this thread handed to zeno.
    static ZENO_FILLS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The outlines this thread handed to zeno.
#[cfg(test)]
pub(crate) fn zeno_fills() -> u64 {
    ZENO_FILLS.with(std::cell::Cell::get)
}

/// The smallest and largest x and y of `points`, or `None` when one is not finite.
fn control_box(points: &[Point]) -> Option<(Point, Point)> {
    let first = *points.first()?;
    let (mut min, mut max) = (first, first);
    for p in points {
        if !(p.x.is_finite() && p.y.is_finite()) {
            return None;
        }
        min = Point::new(min.x.min(p.x), min.y.min(p.y));
        max = Point::new(max.x.max(p.x), max.y.max(p.y));
    }
    Some((min, max))
}

/// Takes read-fonts' path commands into the kept lists as swash's outline took them: a move
/// closes the contour before it, and every curve's control points are kept. Past
/// [`MAX_OUTLINE_POINTS`] points, or twice as many verbs, it takes nothing more and marks the
/// outline as overflowed.
pub(super) struct Pen<'a> {
    points: &'a mut Vec<Point>,
    verbs: &'a mut Vec<Verb>,
    overflowed: &'a mut bool,
}

impl Pen<'_> {
    /// Whether `points` more points and one more verb fit; marks the outline overflowed when
    /// they do not.
    fn fits(&mut self, points: usize) -> bool {
        let fits = !*self.overflowed
            && self.points.len() + points <= MAX_OUTLINE_POINTS
            && self.verbs.len() + 1 < 2 * MAX_OUTLINE_POINTS;
        if !fits {
            *self.overflowed = true;
        }
        fits
    }

    /// Adds `verb` with its `points`, when they fit.
    fn add(&mut self, verb: Verb, points: &[(f32, f32)]) {
        if self.fits(points.len()) {
            reserve_wiped(self.points, points.len(), Point::ZERO);
            reserve_wiped(self.verbs, 1, Verb::Close);
            self.points
                .extend(points.iter().map(|&(x, y)| Point::new(x, y)));
            self.verbs.push(verb);
        }
    }

    /// Closes the open contour, when there is one.
    fn close_open(&mut self) {
        if self.verbs.last().is_some_and(|v| *v != Verb::Close) {
            self.add(Verb::Close, &[]);
        }
    }
}

impl PathSink for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close_open();
        self.add(Verb::MoveTo, &[(x, y)]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.add(Verb::LineTo, &[(x, y)]);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.add(Verb::QuadTo, &[(cx0, cy0), (x, y)]);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.add(Verb::CurveTo, &[(cx0, cy0), (cx1, cy1), (x, y)]);
    }

    fn close(&mut self) {
        self.add(Verb::Close, &[]);
    }
}
