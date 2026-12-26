//! What a `glyf` outline costs, charged before read-fonts reads it: the components of its tree,
//! its points, and the variation data of each part. read-fonts bounds the parts of a tree that
//! have an outline and the points they add up to, but not the empty parts, nor the variations.
//!
//! The variation data of a part is a list of tuples, and what one costs depends on which points
//! it names and on what the part is ([`Tuples::one`]).

use read_fonts::TableProvider;
use read_fonts::limits::MAX_RECURSION_DEPTH;
use read_fonts::model;
use read_fonts::tables::glyf::{Glyf, Glyph};
use read_fonts::tables::gvar::SelectedGvar;
use read_fonts::tables::loca::Loca;
use read_fonts::types::{GlyphId, Uint24};

use super::Work;

/// One part of a tree, found and read three times (here, for its size and for its points), with
/// its variation data looked up.
const PART_WORK: u64 = 90;
/// One point read, scaled and handed to the sink.
const POINT_WORK: u64 = 15;
/// One contour, which may have no point.
const CONTOUR_WORK: u64 = 12;
/// One point of a part turned and moved into place by the composite that names it.
const MOVED_POINT_WORK: u64 = 1;
/// One tuple of a part's variation data, before its axes and points.
const TUPLE_WORK: u64 = 30;
/// One axis of a tuple whose scalar is worked out.
const TUPLE_AXIS_WORK: u64 = 4;
/// One point a tuple names, in a list of its own or in the shared one.
const NAMED_POINT_WORK: u64 = 9;
/// One number of such a list, read to find where the list ends.
const LISTED_POINT_WORK: u64 = 3;
/// One point whose place is worked out from the ones a tuple names.
const WORKED_OUT_WORK: u64 = 2;
/// One place stepped over on the way to a point that a tuple names.
const PASSED_POINT_WORK: u64 = 1;
/// The points of a part that cost one unit in a tuple that moves them all.
const MOVED_TOGETHER: u64 = 4;
/// One byte of such a tuple's deltas.
const DELTA_BYTE_WORK: u64 = 1;
/// One byte of the deltas of a tuple whose deltas are counted, here and by read-fonts, and one
/// place that they reach.
const COUNTED_BYTE_WORK: u64 = 3;
const COUNTED_POINT_WORK: u64 = 3;

/// The phantom points variation data also moves.
const PHANTOM_POINTS: u64 = 4;
/// The places a tuple's points can have: their numbers are 16 bits.
const POINT_NUMBERS: u64 = 1 << 16;
/// The shared peaks whose scalars read-fonts works out for the first glyph drawn at a location,
/// and keeps (`MAX_PRECOMPUTED_SCALARS` in its `model/font.rs`).
const KEPT_PEAKS: u64 = 128;

/// The tables an outline is read from; the ones read-fonts reads them from.
pub(super) struct GlyfTables<'a> {
    glyf: Glyf<'a>,
    loca: Loca<'a>,
    /// The variations, at a location that has any.
    gvar: Option<SelectedGvar<'a>>,
}

/// What a part is, which decides how read-fonts goes through its deltas.
#[derive(Clone, Copy)]
enum Part {
    /// An outline of so many points in so many contours.
    Simple { points: u64, contours: u64 },
    /// So many components.
    Composite { parts: u64 },
    /// Nothing but the phantom points.
    Empty,
}

impl<'a> GlyfTables<'a> {
    /// `None` for a font with no `glyf` outlines.
    pub(super) fn of(font: &'a model::Font) -> Option<Self> {
        let tables = font.tables();
        let (glyf, loca) = tables.selected_glyf_loca(None).ok()?;
        let varies = !font.normalized_coords().is_empty();
        Some(GlyfTables {
            glyf,
            loca,
            gvar: varies.then(|| tables.selected_gvar().ok()).flatten(),
        })
    }

    /// Takes the cost of `glyph` from `work`. False when it is more than is left.
    pub(super) fn charge(&self, glyph: GlyphId, work: &Work) -> bool {
        // Only the first glyph at a location pays for these; which one that is must not decide
        // what is drawn, so each is charged.
        let peaks = self.gvar.as_ref().map_or(0, |gvar| {
            let kept = u64::from(gvar.shared_tuple_count()).min(KEPT_PEAKS);
            kept * u64::from(gvar.axis_count()) * TUPLE_AXIS_WORK
        });
        work.spend(peaks) && self.part(glyph, 0, work).is_some()
    }

    /// Takes the cost of the tree under `glyph`, and answers its points; `None` once the budget
    /// is over. A tree deeper than read-fonts follows costs what it was followed to.
    fn part(&self, glyph: GlyphId, depth: usize, work: &Work) -> Option<u64> {
        let pay = |units: u64| work.spend(units).then_some(());
        pay(PART_WORK)?;
        if depth > MAX_RECURSION_DEPTH {
            return Some(0);
        }
        let Some(found) = self.loca.get(glyph, &self.glyf) else {
            return Some(0);
        };
        let (part, points) = match found.into_glyph() {
            None => (Part::Empty, 0),
            Some(Glyph::Simple(simple)) => {
                let points = simple.num_points() as u64;
                let contours = simple.end_pts_of_contours().len() as u64;
                pay(points * POINT_WORK + contours * CONTOUR_WORK)?;
                (Part::Simple { points, contours }, points)
            }
            Some(Glyph::Composite(composite)) => {
                let (mut points, mut parts) = (0, 0);
                for (part, _) in composite.component_glyphs_and_flags() {
                    let moved = self.part(part, depth + 1, work)?;
                    pay(moved * MOVED_POINT_WORK)?;
                    points += moved;
                    parts += 1;
                }
                (Part::Composite { parts }, points)
            }
        };
        self.variations(glyph, part, work)?;
        Some(points)
    }

    /// Takes what the variation data of `glyph`, which is `part`, costs.
    fn variations(&self, glyph: GlyphId, part: Part, work: &Work) -> Option<()> {
        let Some(gvar) = &self.gvar else {
            return Some(());
        };
        let Ok(Some(data)) = gvar.data_for_gid(glyph) else {
            return Some(());
        };
        let (deltas, headers) = match gvar {
            SelectedGvar::Original(_) => (data.read_at::<u16>(2).map(usize::from), 4),
            SelectedGvar::Extended(_) => {
                (data.read_at::<Uint24>(2).map(|at| at.to_u32() as usize), 5)
            }
        };
        let Ok(deltas) = deltas else {
            return Some(());
        };
        let tuples = Tuples {
            data: data.as_bytes(),
            axes: u64::from(gvar.axis_count()),
            part,
            work,
        };
        tuples.all(headers, deltas)
    }
}

/// The tuples of one part's variation data, and the budget that pays for them.
struct Tuples<'d> {
    data: &'d [u8],
    axes: u64,
    part: Part,
    work: &'d Work,
}

impl Tuples<'_> {
    fn pay(&self, units: u64) -> Option<()> {
        self.work.spend(units).then_some(())
    }

    /// Takes what the tuples cost, whose headers start at `header` and whose deltas at `deltas`;
    /// `None` once the budget is over. A tuple that does not apply at the location costs
    /// read-fonts less than this.
    fn all(&self, mut header: usize, mut deltas: usize) -> Option<()> {
        /// The bits of a tuple count that are the count.
        const COUNT: u16 = 0x0FFF;
        /// The bit of it that says the tuples share a list of point numbers.
        const SHARED_POINTS: u16 = 0x8000;
        // What a tuple's index says of the header and the deltas.
        const PEAK: u16 = 0x8000;
        const RANGE: u16 = 0x4000;
        const OWN_POINTS: u16 = 0x2000;
        let tuples = be16(self.data, 0).unwrap_or(0);
        let mut shared = None;
        if tuples & SHARED_POINTS != 0 {
            let list = packed_points(self.data.get(deltas..).unwrap_or_default(), self.work)?;
            deltas += list.bytes;
            shared = Some(list);
        }
        for _ in 0..tuples & COUNT {
            let (Some(size), Some(index)) = (be16(self.data, header), be16(self.data, header + 2))
            else {
                break;
            };
            self.pay(TUPLE_WORK + self.axes * TUPLE_AXIS_WORK)?;
            let end = deltas + usize::from(size);
            let bytes = self.data.get(deltas..end).unwrap_or_default();
            if index & OWN_POINTS != 0 {
                let own = packed_points(bytes, self.work)?;
                self.one(Some(own), bytes.get(own.bytes..).unwrap_or_default())?;
            } else {
                self.one(shared, bytes)?;
            }
            let records = u64::from(index & PEAK != 0) + 2 * u64::from(index & RANGE != 0);
            header += 4 + (2 * self.axes * records) as usize;
            deltas = end;
        }
        Some(())
    }

    /// Takes what one tuple costs past its header, with the points `list` names and the deltas
    /// `bytes`. read-fonts reads the deltas of
    ///
    /// - an outline by index, and works out the place of every point the list leaves out, one
    ///   contour after another. A list of no points names them all, and no list names none;
    /// - a composite whose list is of no points in the same way, from the first to the last;
    /// - a composite and an empty glyph otherwise by going from place 0 on, up to each point the
    ///   list names, or as far as there are deltas.
    fn one(&self, list: Option<Points>, bytes: &[u8]) -> Option<()> {
        let named = list.map(|list| list.count);
        let points = match self.part {
            Part::Simple { points, .. } => points,
            Part::Composite { parts } => parts,
            Part::Empty => 0,
        } + PHANTOM_POINTS;
        match (self.part, named) {
            (Part::Simple { .. } | Part::Composite { .. }, Some(0)) => {
                self.pay(points / MOVED_TOGETHER + bytes.len() as u64 * DELTA_BYTE_WORK)
            }
            (Part::Simple { contours, .. }, named) => self
                .pay(points * WORKED_OUT_WORK + contours + named.unwrap_or(0) * NAMED_POINT_WORK),
            (_, None | Some(0)) => {
                self.pay(bytes.len() as u64 * COUNTED_BYTE_WORK)?;
                // Two deltas for each place.
                self.pay((delta_count(bytes) / 2).min(POINT_NUMBERS) * COUNTED_POINT_WORK)
            }
            (_, Some(named)) => {
                let last = list.map_or(0, |list| list.last);
                self.pay(named * NAMED_POINT_WORK + last * PASSED_POINT_WORK)
            }
        }
    }
}

/// A list of packed point numbers.
#[derive(Clone, Copy)]
pub(super) struct Points {
    pub count: u64,
    /// The bytes it takes.
    pub bytes: usize,
    /// The last number, or more: a run may be longer than the count needs.
    pub last: u64,
}

/// The packed point numbers `data` starts with, once `work` has paid for reading them; `None` when
/// it cannot.
pub(super) fn packed_points(data: &[u8], work: &Work) -> Option<Points> {
    /// The bit of a run's first byte that says its numbers are of two bytes.
    const WORDS: u8 = 0x80;
    // The count takes one byte, or two with the high bit of the first set.
    let (count, head) = match data.first() {
        Some(count) if count & 0x80 == 0 => (u64::from(*count), 1),
        _ => (be16(data, 0).map_or(0, |n| u64::from(n & 0x7FFF)), 2),
    };
    if !work.spend(count * LISTED_POINT_WORK) {
        return None;
    }
    let (mut seen, mut last, mut at) = (0, 0, head);
    while seen < count {
        let Some(run) = data.get(at) else {
            break;
        };
        let (numbers, words) = (usize::from(run & !WORDS) + 1, run & WORDS != 0);
        let end = at + 1 + numbers * (1 + usize::from(words));
        // The numbers of a run that the data cuts off are read as far as they go. Each is the
        // distance from the one before it.
        let run = &data[at + 1..end.min(data.len())];
        last += if words {
            let words = run.as_chunks().0.iter();
            words.map(|w| u64::from(u16::from_be_bytes(*w))).sum()
        } else {
            run.iter().map(|b| u64::from(*b)).sum::<u64>()
        };
        at = end;
        seen += numbers as u64;
    }
    Some(Points {
        count,
        bytes: at,
        last: last.min(POINT_NUMBERS),
    })
}

/// How many deltas the runs of `bytes` hold: up to 64 for each byte that starts one.
pub(super) fn delta_count(bytes: &[u8]) -> u64 {
    let (mut count, mut at) = (0, 0);
    while let Some(run) = bytes.get(at) {
        let deltas = usize::from(run & 0x3F) + 1;
        // Zeros take no byte; the others one, two or four each.
        let width = [1, 2, 0, 4][usize::from(run >> 6)];
        at += 1 + deltas * width;
        count += deltas as u64;
    }
    count
}

/// The big-endian `u16` at `at` in `data`, if it is there.
fn be16(data: &[u8], at: usize) -> Option<u16> {
    data.get(at..)?
        .first_chunk()
        .map(|b| u16::from_be_bytes(*b))
}
