//! What one glyph may cost. A font is outside input, and a glyph is drawn on the UI thread the
//! first time it is seen, so no glyph may hold that thread: each has a budget of work, spent
//! before the work it pays for is done, and a glyph that would pass it is not drawn.
//!
//! The work is counted, not timed: a count is the same on every device and under any load, so
//! a glyph that draws once always draws. One unit is about a nanosecond of a release build on
//! an Apple M4; each cost is what a hostile font can make its step take there, rounded up, with
//! data that no branch predictor follows and memory that is new.
//!
//! [`OutlineReader`] is the one way to an outline: it charges a charstring as the evaluator asks
//! for its bytes ([`charstring`]) and a `glyf` tree before read-fonts walks it ([`glyf`]). The fill
//! of a glyph counts its own lines and pixels ([`super::fill`]) and stops when the budget does.
//! [`crate::colr`] charges every outline, fill and pass over the pixels of a colour glyph to that
//! glyph's own budgets.
//!
//! The tests hold each count to numbers worked out by hand and to what read-fonts says it read
//! (`tests/hostile.rs`, `tests/oracle.rs`); `tests/times.rs` measures the time.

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

/// The work reading the outline of one grey glyph may cost. What real glyphs need of this and of the
/// constants below is in `docs/architecture.md` §14, as `tests/times.rs` prints it.
pub(crate) const GLYPH_READ_WORK: u64 = 370_000;

/// The work one grey glyph may cost at any size, reading its outline and filling it together.
pub(crate) const GLYPH_WORK: u64 = 650_000;

/// The work it may cost besides for each pixel of its size: the edges of a glyph drawn larger
/// cross more pixels.
pub(crate) const GLYPH_PX_WORK: u64 = 2_700;

/// The most work it may cost, a millisecond's, up to the size where [`LARGE_GLYPH_PX_WORK`] gives
/// more.
pub(crate) const MAX_GLYPH_WORK: u64 = 950_000;

/// The work a large glyph may cost for each pixel of its size, which is more than that from 559 px
/// on. The costliest real glyphs need it: Apple Symbols has one that takes 1.3 ms at 2,000 px.
pub(crate) const LARGE_GLYPH_PX_WORK: u64 = 1_700;

/// The largest box a grey glyph may fill, in square ems: its bitmap is made and swept whatever its
/// edges. The largest takes 30 (Zapfino).
pub(crate) const MAX_GLYPH_SQUARE_EMS: f32 = 256.0;

/// The work the outlines and the clip boxes of one colour glyph may cost at any size: those outlines
/// it has not painted yet read, flattened and filled, and read for its box too when its font gives
/// none. With the constant below it is at least three times what any emoji of Noto Color Emoji 2.051
/// takes, at every size: the costliest takes 825,116 at 5 px, 854,806 at 32 px and 3,148,493 at
/// 737 px (`colr/glyph/tests/real.rs` prints them).
pub(crate) const COLOR_OUTLINE_WORK: u64 = 2_470_000;

/// The work they may cost besides for each pixel of its size.
pub(crate) const COLOR_OUTLINE_PX_WORK: u64 = 9_500;

/// The work the passes over a colour glyph's pixels may cost at any size. With the constant below it
/// is at least four times what any of those emoji takes, at every size: the costliest takes 198,533
/// at 5 px, 237,750 at 32 px and 38,846,850 at 839 px.
pub(crate) const COLOR_PASS_WORK: u64 = 800_000;

/// The work they may cost besides for each square pixel of its em.
pub(crate) const COLOR_PASS_PX_WORK: u64 = 222;

/// The most work the passes may cost whatever its size: what they may at the largest size a colour
/// glyph is drawn at.
pub(crate) const MAX_COLOR_PASS_WORK: u64 = 234_000_000;

/// Moving one point of an outline for synthetic bold.
pub(super) const EMBOLDENED_POINT_WORK: u64 = 10;

/// A budget of work and what is left of it.
pub(crate) struct Work {
    units: u64,
    left: Cell<u64>,
    /// The units taken for work that turned out not to be there.
    unused: Cell<u64>,
    /// The units of work done that none were taken for.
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

    /// The budget for reading the outline of one grey glyph.
    pub(crate) fn of_reading() -> Self {
        Work::new(GLYPH_READ_WORK)
    }

    /// The budget of one grey glyph at `px`.
    pub(crate) fn of_glyph(px: f32) -> Self {
        // No atlas holds a glyph near the largest size counted here.
        let px = u64::from(px as u16);
        let most = (GLYPH_WORK + px * GLYPH_PX_WORK).min(MAX_GLYPH_WORK);
        Work::new(most.max(px * LARGE_GLYPH_PX_WORK))
    }

    /// Takes `units` from the budget. False when fewer are left, and from then on: the work they
    /// pay for is not to be done, nor any after it.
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

    /// Refuses every step from now on; what was spent stays spent.
    pub(crate) fn refuse(&self) {
        self.over.set(true);
    }

    /// Whether a step was refused.
    pub(crate) fn is_over(&self) -> bool {
        self.over.get()
    }

    /// Notes that `units` of what was taken paid for the most a step could cost, and not for what
    /// it did. They stay taken: what a glyph may cost does not turn on it.
    fn note_unused(&self, units: u64) {
        self.unused.set(self.unused.get() + units);
    }

    /// Notes `units` of work done beside what the budget is for, which something else bounds.
    fn note_untaken(&self, units: u64) {
        self.untaken.set(self.untaken.get() + units);
    }

    /// Takes what `part`, a budget within this one, had taken from it.
    pub(crate) fn spend_part(&self, part: &Work) {
        if self.spend(part.units - part.left.get()) {
            self.note_unused(part.unused.get());
            self.note_untaken(part.untaken.get());
        }
    }

    /// The work done, for a glyph that was refused in the end too.
    pub(crate) fn spent(&self) -> u64 {
        self.units - self.left.get() - self.unused.get() + self.untaken.get()
    }

    /// The units not spent.
    pub(crate) fn left(&self) -> u64 {
        self.left.get()
    }
}

/// The budgets of one colour glyph. They are two, as they grow apart: the passes over its pixels
/// cost more with the square of its size, and its outlines do not.
pub(crate) struct ColorWork {
    /// Reading the outlines it is painted from and filling them.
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

    /// The budgets of a glyph at `px`, which is below the largest side a colour glyph has.
    pub(crate) fn of_glyph(px: f32) -> Self {
        let outlines = COLOR_OUTLINE_WORK + u64::from(px as u16) * COLOR_OUTLINE_PX_WORK;
        let em = u64::from(px as u16) * u64::from(px as u16);
        let passes = COLOR_PASS_WORK + em * COLOR_PASS_PX_WORK;
        ColorWork::new(outlines, passes.min(MAX_COLOR_PASS_WORK))
    }

    /// The units not spent of both.
    pub(crate) fn left(&self) -> u64 {
        self.outlines.left() + self.passes.left()
    }

    /// The units spent of both.
    pub(crate) fn spent(&self) -> u64 {
        self.outlines.spent() + self.passes.spent()
    }

    /// Whether a step was refused, by either.
    pub(crate) fn is_over(&self) -> bool {
        self.outlines.is_over() || self.passes.is_over()
    }
}

/// What reading an outline gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    /// The sink has it.
    Drawn,
    /// The font has none for the glyph, or read-fonts cannot read it.
    Absent,
    /// It costs more than the budget has left, or needs more working memory than
    /// [`MAX_OUTLINE_MEMORY_BYTES`](super::outline::MAX_OUTLINE_MEMORY_BYTES). The sink may
    /// hold a part of it.
    Refused,
}

/// The outlines of a font model at its location, each read within a budget. `VARC` is left out:
/// read-fonts draws a variable composite from up to 2,048 other glyphs with no count to bound
/// them by, no font the framework is used with has one, and swash drew none. Such a glyph is
/// drawn from the outline its font gives it in `glyf`, `CFF2` or `CFF`.
pub(crate) struct OutlineReader<'a> {
    glyphs: OutlineGlyphs<'a>,
    glyf: Option<GlyfTables<'a>>,
    /// What the variation operators of a font of charstrings cost.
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

    /// Draws `glyph` into `sink`, at `ppem` pixels per em or in font units, and takes what it
    /// costs from `work`. `memory` lends read-fonts the working memory it asks for, or `None`
    /// past [`MAX_OUTLINE_MEMORY_BYTES`](super::outline::MAX_OUTLINE_MEMORY_BYTES).
    pub(crate) fn draw<'m>(
        &self,
        glyph: GlyphId,
        ppem: Option<f32>,
        memory: impl FnOnce(usize) -> Option<&'m mut [u8]>,
        work: &Work,
        sink: &mut dyn PathSink,
    ) -> Read {
        // read-fonts walks a composite's tree when it is asked for the glyph.
        if let Some(glyf) = &self.glyf
            && !glyf.charge(glyph, work)
        {
            return Read::Refused;
        }
        // It reads the glyph's Private DICT again when the font has more than it keeps.
        if let Some(index) = self.unkept_dicts(glyph) {
            if !work.spend(2 * MAX_DICT_WORK) {
                return Read::Refused;
            }
            // What they do cost is looked up, which reads them once more, and the top DICT too.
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

    /// The Font DICT of `glyph` when read-fonts reads it and its Private DICT each time it is asked
    /// for the glyph: when it does not keep them.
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
