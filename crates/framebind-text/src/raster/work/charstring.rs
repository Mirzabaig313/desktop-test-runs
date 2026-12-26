//! `CFF` and `CFF2` charstrings within a budget. read-fonts' evaluator asks a context for each
//! subroutine and each part of an accented character by its bytes; the context here charges
//! them first and refuses them past the budget, which ends the glyph. An operation reads at
//! least one byte, so the bytes bound the operations, and the few operators that cost more than
//! their bytes are counted in them and charged apart.

use read_fonts::FontData;
use read_fonts::model::Error;
use read_fonts::model::glyph::outline::{DrawOptions, PathSink, cff::CffGlyph};
use read_fonts::ps::PredefinedEncoding;
use read_fonts::ps::cff::charset::{Charset, CharsetKind, CustomCharset};
use read_fonts::ps::cff::{CffFontRef, blend::BlendState, index::Index};
use read_fonts::ps::charstring::{
    CharstringContext, CharstringKind, NopFilterSink, TransformSink, evaluate,
};

use super::Work;
use crate::font::{MAX_REGION_INDEXES, PRECOMPUTED_REGIONS, most_regions};

/// One byte of a charstring: an operator, or an operand and the edge it draws.
const BYTE_WORK: u64 = 12;
/// Finding a charstring and starting on it.
const CALL_WORK: u64 = 20;
/// A flex, which draws two curves whether the stack has their points or not.
const FLEX_WORK: u64 = 12;
/// A `roll` over the whole stack of 513 values.
const ROLL_WORK: u64 = 1_000;
/// A `sqrt`, which divides until it converges.
const SQRT_WORK: u64 = 50;
/// One axis of a region whose scalar is worked out, or one value of a region added.
const REGION_AXIS_WORK: u64 = 4;
/// One range of a charset looked at for one part of an accented character.
const CHARSET_RANGE_WORK: u64 = 1;

/// Draws `glyph` as read-fonts' own `CffGlyph::draw` does, but for the budget. `blend` is what
/// the variation operators of its font cost. `None` when the charstring is broken, or `work` is
/// over.
pub(super) fn draw(
    glyph: &CffGlyph<'_>,
    blend: BlendWork,
    options: &DrawOptions,
    work: &Work,
    mut sink: &mut dyn PathSink,
) -> Option<()> {
    let (font, subfont) = (glyph.cff_font(), glyph.subfont());
    let subrs = match subfont.subrs_offset() {
        0 => Index::Empty,
        at => Index::new(font.data().get(at as usize..)?, font.version() == 2).ok()?,
    };
    let context = Charged {
        font,
        parts: (font.data(), font.charstrings(), font.global_subrs(), &subrs),
        blend,
        work,
    };
    let program = font.charstrings().get(glyph.glyph().to_u32() as usize)?;
    context.charge(program).ok()?;
    // A charstring starts on a subtable of the store, as a `vsindex` does.
    if !work.spend(blend.switch) {
        return None;
    }
    let state = font.var_store().and_then(|store| {
        BlendState::new(store.clone(), glyph.normalized_coords(), subfont.vs_index()).ok()
    });
    let mut filter = NopFilterSink::new(&mut sink);
    let mut transformed = TransformSink::new(&mut filter, font.transform(subfont, options.ppem));
    evaluate(&context, state, program, &mut transformed).ok()?;
    Some(())
}

/// What the variation operators of a font cost.
#[derive(Clone, Copy, Default)]
pub(crate) struct BlendWork {
    /// A `blend`, which walks every region of the data subtable in use.
    blend: u64,
    /// A `vsindex`, which works out the first regions of the subtable it names.
    switch: u64,
}

impl BlendWork {
    /// The cost over the largest data subtable of the font's store, which passed
    /// [`crate::font`]'s check of its regions.
    pub(crate) fn of(font: &CffFontRef<'_>) -> Self {
        let Some(store) = font.var_store() else {
            return BlendWork::default();
        };
        // The region list starts with the number of axes of each region.
        let axes = store
            .variation_region_list()
            .and_then(|list| list.offset_data().read_at::<u16>(0))
            .map_or(0, u64::from);
        // The subtables are counted by the font: past a few, the bound the open put on each.
        let regions = if store.item_variation_data().len() > usize::from(MAX_REGION_INDEXES) {
            u64::from(MAX_REGION_INDEXES)
        } else {
            most_regions(store)
        };
        let kept = regions.min(PRECOMPUTED_REGIONS);
        BlendWork {
            blend: REGION_AXIS_WORK * (regions + (regions - kept) * axes),
            switch: REGION_AXIS_WORK * kept * axes,
        }
    }

    /// What reading `dict` takes, a DICT of any kind, with its `blend`s.
    pub(crate) fn of_dict(self, dict: &[u8]) -> u64 {
        const BLEND: u8 = 23;
        const VSINDEX: u8 = 22;
        let [blends, switches] = counts_of(dict, [BLEND, VSINDEX]);
        // It starts on the store's first subtable.
        dict.len() as u64 * BYTE_WORK + blends * self.blend + (1 + switches) * self.switch
    }
}

/// How many bytes of `program` are each of `ops`. They are counted in bytes, of which the compiler
/// adds many at once: every charstring of a glyph is counted each time the glyph is read.
fn counts_of<const N: usize>(program: &[u8], ops: [u8; N]) -> [u64; N] {
    let mut counts = [0; N];
    for part in program.chunks(usize::from(u8::MAX)) {
        let mut in_part = [0u8; N];
        for b in part {
            for (count, op) in in_part.iter_mut().zip(ops) {
                *count += u8::from(*b == op);
            }
        }
        for (count, in_part) in counts.iter_mut().zip(in_part) {
            *count += u64::from(in_part);
        }
    }
    counts
}

/// read-fonts' own context with each charstring it hands out charged first.
struct Charged<'a> {
    font: &'a CffFontRef<'a>,
    parts: (&'a [u8], &'a Index<'a>, &'a Index<'a>, &'a Index<'a>),
    blend: BlendWork,
    work: &'a Work,
}

impl Charged<'_> {
    /// `program`, once the budget has paid for it.
    fn charge<'p>(&self, program: &'p [u8]) -> Result<&'p [u8], Error> {
        let bytes = program.len() as u64 * BYTE_WORK + CALL_WORK;
        if self.work.spend(bytes) && self.work.spend(self.apart(program)) {
            Ok(program)
        } else {
            Err(Error::LimitExceeded)
        }
    }

    /// What the operators of `program` cost past their bytes. A byte of an operand counts as the
    /// operator it looks like: never too few.
    fn apart(&self, program: &[u8]) -> u64 {
        const VSINDEX: u8 = 15;
        const BLEND: u8 = 16;
        const ESCAPE: u8 = 12;
        let [blends, switches, escapes] = counts_of(program, [BLEND, VSINDEX, ESCAPE]);
        let blends = if self.blend.blend > 0 {
            blends * self.blend.blend + switches * self.blend.switch
        } else {
            0
        };
        if escapes == 0 {
            return blends;
        }
        let escaped = program.windows(2).filter(|pair| pair[0] == ESCAPE);
        let costs = escaped.map(|pair| match pair[1] {
            // `hflex`, `flex`, `hflex1` and `flex1`.
            34..=37 => FLEX_WORK,
            26 => SQRT_WORK,
            30 => ROLL_WORK,
            _ => 0,
        });
        blends + costs.sum::<u64>()
    }
}

/// The charset of `font` as read-fonts reads it for an accented character, held to the ranges
/// that can name a glyph. Each range names one glyph or more, so those past the glyph count
/// name none, but read-fonts' search goes on through them to the end of the table. `None` for a
/// font that has no accented characters: a `CFF2` font.
pub(super) fn charset<'a>(font: &CffFontRef<'a>) -> Option<Charset<'a>> {
    if font.version() == 2 {
        return None;
    }
    let glyphs = font.num_glyphs();
    // A font with none, and one keyed by CIDs, whose charset is no list of names, have the
    // standard one.
    let Some(charset) = font.charset().filter(|_| !font.is_cid()) else {
        return Charset::new(FontData::default(), 0, glyphs);
    };
    let (table, range) = match charset.kind() {
        CharsetKind::Custom(CustomCharset::Format1(ranges)) => (ranges.offset_data(), 3),
        CharsetKind::Custom(CustomCharset::Format2(ranges)) => (ranges.offset_data(), 4),
        _ => return Some(charset),
    };
    // The table runs from the charset's place to the end of the data.
    let at = font.data().len().checked_sub(table.len())?;
    let end = at + 1 + range * glyphs as usize;
    let data = font.data().get(..end).unwrap_or(font.data());
    Charset::new(FontData::new(data), at, glyphs)
}

impl CharstringContext for Charged<'_> {
    fn kind(&self) -> CharstringKind {
        self.parts.kind()
    }

    fn seac_components(&self, base_code: i32, accent_code: i32) -> Result<[&[u8]; 2], Error> {
        // Each part is looked for along the font's list of glyph names.
        let ranges = 2 * u64::from(self.font.num_glyphs());
        if !self.work.spend(ranges * CHARSET_RANGE_WORK) {
            return Err(Error::LimitExceeded);
        }
        let charset = charset(self.font).ok_or(Error::MissingResource)?;
        let part = |code: i32| {
            let name = PredefinedEncoding::Standard.sid(u8::try_from(code).ok()?)?;
            let glyph = charset.glyph_id(name)?;
            self.font.charstrings().get(glyph.to_u32() as usize)
        };
        let accent = part(accent_code).ok_or(Error::InvalidOperation)?;
        let base = part(base_code).ok_or(Error::InvalidOperation)?;
        Ok([self.charge(base)?, self.charge(accent)?])
    }

    fn global_subr(&self, index: i32) -> Result<&[u8], Error> {
        self.charge(self.parts.global_subr(index)?)
    }

    fn subr(&self, index: i32) -> Result<&[u8], Error> {
        self.charge(self.parts.subr(index)?)
    }
}
