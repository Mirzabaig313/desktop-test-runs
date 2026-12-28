//! The work budget of one glyph. A font is outside input and a glyph is drawn on the UI thread, so
//! no glyph may hold that thread: work is spent before it is done, and a glyph that would pass its
//! budget is not drawn.
//!
//! Work is counted, not timed, so that a glyph draws or not on every device and under any load. One
//! unit is about a nanosecond on an Apple M4. Each cost is what the worst input makes a step take
//! there, rounded up.
//!
//! [`OutlineReader`] charges a charstring as the evaluator asks for its bytes ([`charstring`]) and
//! a `glyf` tree before read-fonts walks it ([`glyf`]). [`super::fill`] counts its own lines and
//! pixels. [`crate::colr`] charges everything to the budgets of the colour glyph.

mod charstring;
mod glyf;

use std::cell::Cell;

use read_fonts::model;
use read_fonts::model::glyph::GlyphSourceOrder;
use read_fonts::model::glyph::outline::{
    DrawMemory, DrawOptions, OutlineGlyph, OutlineGlyphs, PathSink,
};
use read_fonts::types::GlyphId;

use crate::font::{MAX_DICT_WORK, subfont_work};

pub(crate) use charstring::BlendWork;
use glyf::GlyfTables;

pub(crate) const GLYPH_READ_WORK: u64 = 370_000;

/// Budget for reading and filling a grey glyph, at any size.
pub(crate) const GLYPH_WORK: u64 = 650_000;

/// Added for each pixel of the size, since the edges of a larger glyph cross more pixels.
pub(crate) const GLYPH_PX_WORK: u64 = 2_700;

/// The most a grey glyph may cost, about a millisecond, unless [`LARGE_GLYPH_PX_WORK`] gives more.
pub(crate) const MAX_GLYPH_WORK: u64 = 950_000;

/// Budget of a large glyph for each pixel of its size. It passes [`MAX_GLYPH_WORK`] from 559 px on.
/// The costliest real glyphs need it.
pub(crate) const LARGE_GLYPH_PX_WORK: u64 = 1_700;

/// The largest box of a grey glyph, in square ems, since its bitmap is made and swept whatever its
/// edges. The largest real one takes 30 (Zapfino).
pub(crate) const MAX_GLYPH_SQUARE_EMS: f32 = 256.0;

/// Budget for the outlines and clip boxes of a colour glyph, at any size. With
/// [`COLOR_OUTLINE_PX_WORK`] it is at least three times what the costliest emoji of Noto Color
/// Emoji 2.051 takes.
pub(crate) const COLOR_OUTLINE_WORK: u64 = 2_470_000;

/// Added for each pixel of the size.
pub(crate) const COLOR_OUTLINE_PX_WORK: u64 = 9_500;

/// Budget for the passes over a colour glyph's pixels, at any size. With [`COLOR_PASS_PX_WORK`] it
/// is at least four times what the costliest of those emoji takes.
pub(crate) const COLOR_PASS_WORK: u64 = 800_000;

/// Added for each square pixel of the em.
pub(crate) const COLOR_PASS_PX_WORK: u64 = 222;

/// The most the passes may cost: their budget at the largest size of a colour glyph.
pub(crate) const MAX_COLOR_PASS_WORK: u64 = 234_000_000;

/// Moving one point of an outline for synthetic bold.
pub(super) const EMBOLDENED_POINT_WORK: u64 = 10;

/// A budget of work and what is left of it.
pub(crate) struct Work {
    units: u64,
    left: Cell<u64>,
    /// Units taken for work that was not needed.
    unused: Cell<u64>,
    /// Units of work done that were not taken.
    untaken: Cell<u64>,
    over: Cell<bool>,
}

impl Work {
    pub(crate) fn new(units: u64) -> Self {
        Work {
            units,
            left: Cell::new(units),
            unused: Cell::new(0),
            untaken: Cell::new(0),
            over: Cell::new(false),
        }
    }

    /// Counts work that something else bounds.
    pub(crate) fn unbounded() -> Self {
        Work::new(u64::MAX)
    }

    pub(crate) fn of_reading() -> Self {
        Work::new(GLYPH_READ_WORK)
    }

    /// The budget of a grey glyph at `px`.
    pub(crate) fn of_glyph(px: f32) -> Self {
        // Saturates far above any size an atlas holds.
        let px = u64::from(px as u16);
        let most = (GLYPH_WORK + px * GLYPH_PX_WORK).min(MAX_GLYPH_WORK);
        Work::new(most.max(px * LARGE_GLYPH_PX_WORK))
    }

    /// Takes `units` from the budget. Returns false when fewer are left, and on every later call.
    /// The caller must then stop.
    pub(crate) fn spend(&self, units: u64) -> bool {
        match self.left.get().checked_sub(units) {
            Some(left) if !self.over.get() => {
                self.left.set(left);
                true
            }
            _ => {
                self.over.set(true);
                false
            }
        }
    }

    /// Refuses every step from now on. What was spent stays spent.
    pub(crate) fn refuse(&self) {
        self.over.set(true);
    }

    pub(crate) fn is_over(&self) -> bool {
        self.over.get()
    }

    /// Notes that `units` of what was taken were not needed. They stay taken, so that whether a
    /// glyph draws does not depend on them.
    fn note_unused(&self, units: u64) {
        self.unused.set(self.unused.get() + units);
    }

    /// Notes `units` of work outside the budget, which something else bounds.
    fn note_untaken(&self, units: u64) {
        self.untaken.set(self.untaken.get() + units);
    }

    /// Takes from this budget what `part` has spent.
    pub(crate) fn spend_part(&self, part: &Work) {
        if self.spend(part.units - part.left.get()) {
            self.note_unused(part.unused.get());
            self.note_untaken(part.untaken.get());
        }
    }

    /// The work done, also for a glyph that was refused.
    pub(crate) fn spent(&self) -> u64 {
        self.units - self.left.get() - self.unused.get() + self.untaken.get()
    }

    pub(crate) fn left(&self) -> u64 {
        self.left.get()
    }
}

/// The two budgets of a colour glyph. The passes over its pixels grow with the square of its size,
/// its outlines do not.
pub(crate) struct ColorWork {
    /// Reading and filling its outlines.
    pub(crate) outlines: Work,
    /// Walking its paints and painting its pixels.
    pub(crate) passes: Work,
}

impl ColorWork {
    pub(crate) fn new(outlines: u64, passes: u64) -> Self {
        ColorWork {
            outlines: Work::new(outlines),
            passes: Work::new(passes),
        }
    }

    /// The budgets of a glyph at `px`, which is below the largest side of a colour glyph.
    pub(crate) fn of_glyph(px: f32) -> Self {
        let outlines = COLOR_OUTLINE_WORK + u64::from(px as u16) * COLOR_OUTLINE_PX_WORK;
        let em = u64::from(px as u16) * u64::from(px as u16);
        let passes = COLOR_PASS_WORK + em * COLOR_PASS_PX_WORK;
        ColorWork::new(outlines, passes.min(MAX_COLOR_PASS_WORK))
    }

    pub(crate) fn left(&self) -> u64 {
        self.outlines.left() + self.passes.left()
    }

    pub(crate) fn spent(&self) -> u64 {
        self.outlines.spent() + self.passes.spent()
    }

    pub(crate) fn is_over(&self) -> bool {
        self.outlines.is_over() || self.passes.is_over()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    Drawn,
    /// The font has no outline for the glyph, or it cannot be read.
    Absent,
    /// The outline costs more than the budget has left, or needs more working memory than
    /// [`MAX_OUTLINE_MEMORY_BYTES`](super::outline::MAX_OUTLINE_MEMORY_BYTES). The sink may hold a
    /// part of it.
    Refused,
}

/// The outlines of a font model at its location, each read within a budget. `VARC` is not read,
/// because a variable composite draws up to 2,048 other glyphs with no count to bound them by. Such
/// a glyph is drawn from its `glyf`, `CFF2` or `CFF` outline.
pub(crate) struct OutlineReader<'a> {
    glyphs: OutlineGlyphs<'a>,
    glyf: Option<GlyfTables<'a>>,
    /// What the variation operators of a `CFF` or `CFF2` font cost.
    blend: BlendWork,
}

impl<'a> OutlineReader<'a> {
    pub(crate) fn new(font: &'a model::Font) -> Self {
        let glyphs = font.outline_glyphs_with(GlyphSourceOrder::BASE_OUTLINES);
        OutlineReader {
            glyphs,
            glyf: GlyfTables::of(font),
            blend: glyphs.cff_font().map(BlendWork::of).unwrap_or_default(),
        }
    }

    /// Draws `glyph` into `sink`, at `ppem` pixels per em or in font units, and charges `work`.
    /// `memory` lends the working memory, or `None` past
    /// [`MAX_OUTLINE_MEMORY_BYTES`](super::outline::MAX_OUTLINE_MEMORY_BYTES).
    pub(crate) fn draw<'m>(
        &self,
        glyph: GlyphId,
        ppem: Option<f32>,
        memory: impl FnOnce(usize) -> Option<&'m mut [u8]>,
        work: &Work,
        sink: &mut dyn PathSink,
    ) -> Read {
        // `glyphs.get` below walks a composite's tree, so this comes first.
        if let Some(glyf) = &self.glyf
            && !glyf.charge(glyph, work)
        {
            return Read::Refused;
        }
        // `glyphs.get` reads the glyph's Private DICT again when the font has more than it keeps.
        if let Some(index) = self.unkept_dicts(glyph) {
            if !work.spend(2 * MAX_DICT_WORK) {
                return Read::Refused;
            }
            // Reads the DICTs once more to find what they do cost.
            let cff = self.glyphs.cff_font();
            let dicts = cff.and_then(|font| subfont_work(font, index));
            let (top, read) = dicts.unwrap_or_default();
            work.note_unused((2 * MAX_DICT_WORK).saturating_sub(read));
            work.note_untaken(top + read);
        }
        let Some(outline) = self.glyphs.get(glyph) else {
            return Read::Absent;
        };
        let options = DrawOptions::new().with_ppem(ppem);
        let drawn = match &outline {
            OutlineGlyph::Cff(glyph) => {
                charstring::draw(glyph, self.blend, &options, work, sink).is_some()
            }
            _ => {
                let Some(memory) = memory(outline.required_memory_size()) else {
                    return Read::Refused;
                };
                outline
                    .draw(&options, DrawMemory::from(memory), sink)
                    .is_ok()
            }
        };
        match drawn {
            _ if work.is_over() => Read::Refused,
            true => Read::Drawn,
            false => Read::Absent,
        }
    }

    /// The Font DICT of `glyph`, when read-fonts does not keep it and reads it again for each
    /// glyph.
    fn unkept_dicts(&self, glyph: GlyphId) -> Option<u16> {
        /// `CACHED_SUBFONTS` in read-fonts' `model/font.rs`.
        const KEPT_DICTS: u16 = 8;
        let font = self.glyphs.cff_font();
        font.and_then(|font| font.subfont_index(glyph))
            .filter(|index| *index >= KEPT_DICTS)
    }
}

#[cfg(test)]
pub(crate) mod tests;
