//! Draws glyph outlines as grey coverage: read-fonts reads the unhinted outline,
//! [`super::embolden`] applies synthetic bold and [`super::fill`] fills it. The coverage is linear,
//! with no gamma, contrast or stem darkening.
//!
//! Fonts are hostile input. The memory, the points, the size and the work of an outline are bounded
//! before anything is allocated for them.

use read_fonts::model;
use read_fonts::model::glyph::outline::PathSink;
use read_fonts::types::GlyphId;
use zeno::{Fill, Point, Vector, Verb};

use super::embolden::embolden;
use super::fill::{FillGrid, FirstRow, MAX_FILL_SIDE_PX, Placed};
use super::wiped::WipedBytes;
use super::work::{EMBOLDENED_POINT_WORK, MAX_GLYPH_SQUARE_EMS, OutlineReader, Read, Work};
use crate::atlas::Bitmap;
use crate::font::Detached;
use crate::wrap::{reserve_wiped, wipe_vec};

/// Most working memory for reading one outline. A `glyf` outline of 65,536 points with variation
/// deltas needs about 2.3 MB. read-fonts does not bound the contours of a composite, which can ask
/// for far more.
pub(crate) const MAX_OUTLINE_MEMORY_BYTES: usize = 4 << 20;

/// Most points kept for one outline, read-fonts' own bound for `glyf`. A `CFF` charstring could
/// otherwise draw nearly a million. The verbs are bounded by twice this.
pub(crate) const MAX_OUTLINE_POINTS: usize = 65_536;

/// Buffers kept between glyphs. They only grow, up to their limits, until [`OutlineScratch::wipe`].
/// The grid frees what a large glyph needed once it is filled.
///
/// No `Debug`, because it holds a glyph's shape.
#[derive(Default)]
pub(crate) struct OutlineScratch {
    points: Vec<Point>,
    verbs: Vec<Verb>,
    /// The last outline had more points or verbs than the pen keeps.
    overflowed: bool,
    memory: Vec<u8>,
    grid: FillGrid,
    /// Work since [`OutlineScratch::take_spent`].
    spent: u64,
}

impl OutlineScratch {
    #[cfg(test)]
    pub(super) fn pen(&mut self) -> Pen<'_> {
        start(&mut self.points, &mut self.verbs, &mut self.overflowed)
    }

    pub(crate) fn memory(&mut self, size: usize) -> Option<&mut [u8]> {
        grown(&mut self.memory, size)
    }

    pub(crate) fn note_spent(&mut self, units: u64) {
        self.spent = self.spent.saturating_add(units);
    }

    /// Returns the work spent since the last call, refused glyphs included.
    pub(crate) fn take_spent(&mut self) -> u64 {
        std::mem::take(&mut self.spent)
    }

    /// The grid that icons and colour glyphs are filled in too.
    pub(crate) fn grid(&mut self) -> &mut FillGrid {
        &mut self.grid
    }

    /// Wipes and frees the buffers. They hold the last glyph's outline, which tells what text was
    /// drawn.
    pub(crate) fn wipe(&mut self) {
        wipe_list(&mut self.points, Point::ZERO);
        wipe_list(&mut self.verbs, Verb::Close);
        wipe_list(&mut self.memory, 0);
        self.points = Vec::new();
        self.verbs = Vec::new();
        self.memory = Vec::new();
        self.overflowed = false;
        self.grid.wipe();
    }

    #[cfg(test)]
    pub(crate) fn memory_len(&self) -> usize {
        self.memory.len()
    }

    /// Spare room included.
    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        self.points.capacity() * std::mem::size_of::<Point>()
            + self.verbs.capacity() * std::mem::size_of::<Verb>()
            + self.memory.capacity()
            + self.grid.held_bytes()
    }
}

/// Overwrites every slot of `values`, spare room included, and empties it. zeno's types have no
/// `zeroize` support.
pub(crate) fn wipe_list<T: Copy>(values: &mut Vec<T>, zero: T) {
    #[cfg(test)]
    crate::atlas::count_wiped(values.capacity() * std::mem::size_of::<T>());
    wipe_vec(values, zero);
    values.clear();
}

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

/// The first `size` bytes of `memory`, grown when needed. `None` past [`MAX_OUTLINE_MEMORY_BYTES`].
fn grown(memory: &mut Vec<u8>, size: usize) -> Option<&mut [u8]> {
    if size > MAX_OUTLINE_MEMORY_BYTES {
        return None;
    }
    // `resize` frees the old block, which holds the last glyph's data.
    if memory.capacity() > 0 && size > memory.capacity() {
        wipe_vec(memory, 0);
    }
    if memory.len() < size {
        memory.resize(size, 0);
    }
    Some(&mut memory[..size])
}

/// How one outline is drawn: the size, the shift to the right (the sub-pixel bucket), the synthetic
/// bold on each edge, and the grey atlas's largest side.
#[derive(Clone, Copy)]
pub(super) struct OutlineSettings {
    pub px: f32,
    pub offset_px: f32,
    pub embolden_px: f32,
    pub max_side_px: u32,
}

pub(super) enum Drawn {
    /// One byte per pixel.
    Coverage(Bitmap),
    /// No contour, a point that is not finite, too many points or verbs, or no pixel covered.
    Blank,
    /// The control box does not fit the grey atlas.
    TooBig,
    /// The font has no outline for the glyph, or it cannot be read.
    NoOutline,
    /// The outline costs more than one glyph may, or needs too much working memory.
    Refused,
}

impl Detached for Drawn {}

/// Draws `glyph` of `font`, which is already at the weight drawn.
pub(super) fn draw(
    font: &model::Font,
    glyph: u16,
    settings: OutlineSettings,
    scratch: &mut OutlineScratch,
) -> Drawn {
    let OutlineScratch {
        points,
        verbs,
        overflowed,
        memory,
        ..
    } = scratch;
    let reading = Work::of_reading();
    let mut pen = start(points, verbs, overflowed);
    // With a size, read-fonts scales a `glyf` outline in 26.6 fixed point.
    let read = OutlineReader::new(font).draw(
        GlyphId::new(u32::from(glyph)),
        Some(settings.px),
        |size| grown(memory, size),
        &reading,
        &mut pen,
    );
    let work = Work::of_glyph(settings.px);
    work.spend_part(&reading);
    let drawn = match read {
        Read::Drawn => fill(scratch, settings, &work),
        Read::Absent => Drawn::NoOutline,
        Read::Refused => Drawn::Refused,
    };
    scratch.note_spent(work.spent());
    drawn
}

/// Fills the outline drawn last, for what is left of `work`.
pub(super) fn fill(scratch: &mut OutlineScratch, settings: OutlineSettings, work: &Work) -> Drawn {
    let OutlineScratch {
        points,
        verbs,
        overflowed,
        grid,
        ..
    } = scratch;
    if *overflowed {
        return Drawn::Blank;
    }
    if verbs.last().is_some_and(|v| *v != Verb::Close) {
        reserve_wiped(verbs, 1, Verb::Close);
        verbs.push(Verb::Close);
    }
    if points.is_empty() {
        return Drawn::Blank;
    }
    if settings.embolden_px != 0.0 {
        if !work.spend(points.len() as u64 * EMBOLDENED_POINT_WORK) {
            return Drawn::Refused;
        }
        embolden(points, verbs, settings.embolden_px, settings.embolden_px);
    }
    // Emboldening can turn points that are far apart into NaN, so this comes after it.
    let Some((min, max)) = control_box(points) else {
        return Drawn::Blank;
    };
    // Rounding out after the offset makes the bitmap at most 2 px wider and taller than the box.
    let side = settings.max_side_px.min(MAX_FILL_SIDE_PX) as f32;
    if !(max.x - min.x + 2.0 < side && max.y - min.y + 2.0 < side) {
        return Drawn::TooBig;
    }
    let square_ems = (max.x - min.x) * (max.y - min.y) / (settings.px * settings.px);
    if square_ems > MAX_GLYPH_SQUARE_EMS {
        return Drawn::Refused;
    }
    let (left, bottom) = ((min.x + settings.offset_px).floor(), min.y.floor());
    let w = ((max.x + settings.offset_px).ceil() - left) as u32;
    let h = (max.y.ceil() - bottom) as u32;
    if w == 0 || h == 0 {
        return Drawn::Blank;
    }
    let placed = Placed {
        width: w,
        height: h,
        shift: Vector::new(-left + settings.offset_px, -bottom),
        first_row: FirstRow::Highest,
        is_dense: true,
    };
    // Wiped when a refused fill drops it.
    let mut data = WipedBytes::zeroed(w as usize * h as usize);
    let is_filled = grid.fill_within(work, placed, (0, 0), &mut data, |edges| {
        zeno::apply((&points[..], &verbs[..]), Fill::NonZero, None, edges);
    });
    grid.free_large();
    if !is_filled {
        return Drawn::Refused;
    }
    Drawn::Coverage(Bitmap {
        w,
        h,
        left: left as i32,
        // Added as `f32`, which stays exact far above the baseline.
        top: (bottom + h as f32) as i32,
        data: data.into_vec(),
    })
}

/// The smallest and largest x and y, or `None` when a point is not finite.
fn control_box(points: &[Point]) -> Option<(Point, Point)> {
    let first = *points.first()?;
    let (mut min, mut max) = (first, first);
    let mut is_finite = true;
    for p in points {
        is_finite &= p.x.is_finite() & p.y.is_finite();
        min = Point::new(min.x.min(p.x), min.y.min(p.y));
        max = Point::new(max.x.max(p.x), max.y.max(p.y));
    }
    is_finite.then_some((min, max))
}

/// Takes read-fonts' path commands into the kept lists. A move closes the contour before it. Past
/// [`MAX_OUTLINE_POINTS`] points, or twice as many verbs, the outline is marked as overflowed.
pub(super) struct Pen<'a> {
    points: &'a mut Vec<Point>,
    verbs: &'a mut Vec<Verb>,
    overflowed: &'a mut bool,
}

impl Pen<'_> {
    /// Whether `points` more points and one more verb fit. Marks the outline overflowed when they
    /// do not.
    fn fits(&mut self, points: usize) -> bool {
        let fits = !*self.overflowed
            && self.points.len() + points <= MAX_OUTLINE_POINTS
            && self.verbs.len() + 1 < 2 * MAX_OUTLINE_POINTS;
        if !fits {
            *self.overflowed = true;
        }
        fits
    }

    fn add<const N: usize>(&mut self, verb: Verb, points: [(f32, f32); N]) {
        if self.fits(N) {
            reserve_wiped(self.points, N, Point::ZERO);
            reserve_wiped(self.verbs, 1, Verb::Close);
            let points = points.map(|(x, y)| Point::new(x, y));
            self.points.extend_from_slice(&points);
            self.verbs.push(verb);
        }
    }

    fn close_open(&mut self) {
        if self.verbs.last().is_some_and(|v| *v != Verb::Close) {
            self.add(Verb::Close, []);
        }
    }
}

impl PathSink for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close_open();
        self.add(Verb::MoveTo, [(x, y)]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.add(Verb::LineTo, [(x, y)]);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.add(Verb::QuadTo, [(cx0, cy0), (x, y)]);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.add(Verb::CurveTo, [(cx0, cy0), (cx1, cy1), (x, y)]);
    }

    fn close(&mut self) {
        self.add(Verb::Close, []);
    }
}
