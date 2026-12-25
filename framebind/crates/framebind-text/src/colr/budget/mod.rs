//! How many paints read-fonts' walk of a `COLR` glyph will visit, counted before the walk.
//!
//! A paint graph is a DAG: a `PaintComposite` can use one subtree as both its source and its
//! backdrop, and a `PaintColrLayers` can list the same layer 255 times. read-fonts walks it as
//! a tree, so a chain of 60 such nodes in a hostile or broken font is 2^60 visits. read-fonts
//! stops a walk at 16,384 paints, and that stop comes only after as many callbacks, each of
//! which can cost a pass over the glyph's pixels; the [`PaintSink`] callbacks have no way to
//! stop the walk sooner. So before the walk (and before the bounds pass, which walks the same
//! graph) this reads only the graph's structure, paint by paint as the walk goes, and adds up the
//! visits the walk would make. A glyph over [`MAX_PAINT_VISITS`] is not walked at all; it
//! falls back to its outline.
//!
//! A version 0 glyph's walk visits one paint per layer, and a base record may name 65,535
//! layers, each an outline read-fonts decodes: its layer count is held to the same budget.
//!
//! Counting reads the child offsets of each paint format and nothing else (no colors,
//! transforms or gradients), so it stays small next to a second, budgeted paint walker. Its
//! own cost is bounded too: it stops once it has looked at [`MAX_PAINT_VISITS`] edges, and a walk
//! within the budget goes along fewer. It keeps no table of the paints it has counted: a real emoji
//! has few that are used twice, and looking each one up took longer than counting it again. It is
//! conservative where it cannot be exact: a cycle or a graph deeper than read-fonts' 64 levels (both
//! of which read-fonts stops with an error, and which no real font has) counts as over the budget. A
//! glyph within the budget therefore never meets read-fonts' own limits on nodes and depth; it can
//! still meet a paint read-fonts cannot read, which stops the walk with an error too.
//!
//! [`PaintSink`]: read_fonts::model::glyph::color::PaintSink

use crate::font::MAX_REGION_INDEXES;

/// The most paints one glyph's walk may visit. The emoji of the Noto Color Emoji subset in
/// the test fixtures visit 7 to 69 (see `budget_covers_real_emoji`); each visit can cost a
/// pass over the glyph's pixels, so this bounds a glyph's painting to a few thousand passes.
pub(crate) const MAX_PAINT_VISITS: u64 = 4096;

/// read-fonts' recursion limit (`read_fonts::limits::MAX_RECURSION_DEPTH`): it stops with an
/// error past this many nested paints.
const MAX_NESTING: usize = 64;

/// Which record of a glyph read-fonts paints: its version 1 paint graph, or its version 0
/// layers (`ColorGlyph::version`). read-fonts paints the layers when the version 1 record is
/// missing or its paint does not read, so the count follows its choice, not the table's.
#[derive(Clone, Copy)]
pub(super) enum Root {
    Graph,
    Layers,
}

/// What a walk visits: its paints, and what read-fonts reads for them that a paint can hold many
/// of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Walk {
    pub(crate) paints: u64,
    /// The stops of its gradients.
    pub(crate) stops: u64,
    /// The deltas its variable paints and stops may take from the variation store.
    pub(crate) deltas: u64,
}

impl Walk {
    fn plus(self, other: Walk) -> Walk {
        Walk {
            paints: self.paints.saturating_add(other.paints),
            stops: self.stops.saturating_add(other.stops),
            deltas: self.deltas.saturating_add(other.deltas),
        }
    }

    /// The units of [`Work`](crate::raster::work::Work) one of read-fonts' walks of the glyph
    /// takes (the bounds pass, or the painting), the drawing itself left out, in the raw table
    /// `colr`; `varies` says whether the font is at a location where deltas count.
    pub(super) fn work(self, colr: &[u8], varies: bool) -> u64 {
        const PAINT_WORK: u64 = 60;
        const STOP_WORK: u64 = 8;
        let delta = if varies { delta_work(colr) } else { 0 };
        (self.paints * PAINT_WORK)
            .saturating_add(self.stops.saturating_mul(STOP_WORK))
            .saturating_add(self.deltas.saturating_mul(delta))
    }
}

/// The work of one delta from the variation store of `colr`: a value for each region its row
/// names (at most [`MAX_REGION_INDEXES`], checked when the font opened), and past the regions
/// whose scalars read-fonts keeps, each axis of the region.
fn delta_work(colr: &[u8]) -> u64 {
    /// `MAX_PRECOMPUTED_SCALARS` in read-fonts' `model/font.rs`.
    const KEPT_REGIONS: u16 = 128;
    const REGION_WORK: u64 = 2;
    let axes = || {
        let store = be32(colr, 30)? as usize;
        let regions = store.checked_add(be32(colr, store.checked_add(2)?)? as usize)?;
        let count = be16(colr, regions.checked_add(2)?)?;
        Some(if count > KEPT_REGIONS {
            u64::from(be16(colr, regions)?)
        } else {
            0
        })
    };
    u64::from(MAX_REGION_INDEXES) * REGION_WORK * (1 + axes().unwrap_or(0))
}

/// What the walk of `glyph` in the raw `COLR` table visits from `root`, at most
/// [`MAX_PAINT_VISITS`] paints, or `None` when that is over the budget or cannot be counted
/// exactly enough (a cycle, or nesting past read-fonts' limit). A glyph the table does not
/// describe counts 0. A version 0 root counts one visit per layer.
pub(crate) fn count(colr: &[u8], glyph: u16, root: Root) -> Option<Walk> {
    let mut graph = Graph::new(colr);
    match root {
        Root::Graph => graph
            .base_paint(glyph)
            .map_or(Some(Walk::default()), |paint| graph.paint(paint)),
        Root::Layers => {
            let paints = graph.v0_layers(glyph).unwrap_or(0);
            (paints <= MAX_PAINT_VISITS).then_some(Walk {
                paints,
                ..Walk::default()
            })
        }
    }
}

/// Whether the raw `COLR` table has a record for `glyph`, a BaseGlyphPaintRecord or a version 0
/// BaseGlyphRecord, found as read-fonts finds it, whether or not its paint reads.
pub(super) fn has_record(colr: &[u8], glyph: u16) -> bool {
    let graph = Graph::new(colr);
    graph.base_paint(glyph).is_some() || graph.v0_layers(glyph).is_some()
}

struct Graph<'a> {
    colr: &'a [u8],
    /// Offsets of the BaseGlyphList and LayerList (0 when absent).
    base_list: usize,
    layer_list: usize,
    /// The paints being counted, outermost first.
    path: Vec<usize>,
    /// Edges looked at so far.
    work: u64,
}

impl<'a> Graph<'a> {
    fn new(colr: &'a [u8]) -> Self {
        // A version 0 table has no BaseGlyphList or LayerList (those offsets are v0 data).
        let v1 = be16(colr, 0) == Some(1);
        let offset = |at: usize| {
            if v1 {
                be32(colr, at).map_or(0, |o| o as usize)
            } else {
                0
            }
        };
        Graph {
            colr,
            base_list: offset(14),
            layer_list: offset(18),
            path: Vec::new(),
            work: 0,
        }
    }

    /// The walk that paints `glyph`: its version 1 paint graph, else its version 0 layers.
    fn glyph(&mut self, glyph: u16) -> Option<Walk> {
        match self.base_paint(glyph) {
            Some(paint) => self.paint(paint),
            // A version 0 record: one visit per layer, no nesting.
            None => Some(Walk {
                paints: self.v0_layers(glyph).unwrap_or(0),
                ..Walk::default()
            }),
        }
    }

    /// The paint offset of `glyph`'s BaseGlyphPaintRecord, the one read-fonts paints.
    fn base_paint(&self, glyph: u16) -> Option<usize> {
        if self.base_list == 0 {
            return None;
        }
        let count = be32(self.colr, self.base_list)? as usize;
        let at = find_record(self.colr, self.base_list + 4, count, glyph)?;
        Some(self.base_list + be32(self.colr, at + 2)? as usize)
    }

    /// The layer count of `glyph`'s version 0 BaseGlyphRecord, the one read-fonts paints.
    fn v0_layers(&self, glyph: u16) -> Option<u64> {
        let count = usize::from(be16(self.colr, 2)?);
        let records = be32(self.colr, 4)? as usize;
        let at = find_record(self.colr, records, count, glyph)?;
        be16(self.colr, at + 4).map(u64::from)
    }

    /// The walk under the paint at `offset`, itself included; nothing when there is no paint
    /// there.
    fn paint(&mut self, offset: usize) -> Option<Walk> {
        let Some(format) = self.colr.get(offset).copied() else {
            return Some(Walk::default());
        };
        if self.path.contains(&offset) || self.path.len() >= MAX_NESTING {
            return None;
        }
        self.path.push(offset);
        let mut total = self.alone(offset, format);
        let mut children = 0;
        while let Some(child) = self.child(offset, format, children) {
            children += 1;
            self.work += 1;
            if self.work > MAX_PAINT_VISITS {
                return None;
            }
            total = total.plus(match child {
                Child::Paint(at) => self.paint(at)?,
                Child::Glyph(g) => self.glyph(g)?,
            });
            if total.paints > MAX_PAINT_VISITS {
                return None;
            }
        }
        self.path.pop();
        Some(total)
    }

    /// The paint at `offset` (of `format`) without what it walks into.
    fn alone(&self, offset: usize, format: u8) -> Walk {
        /// The most deltas a paint takes itself: a transform's six, or a gradient's geometry.
        const PAINT_DELTAS: u64 = 6;
        /// A stop's: its offset and its alpha.
        const STOP_DELTAS: u64 = 2;
        // The variable form of each paint is the odd format after it, from the solids (2 and 3)
        // to the skews (28 to 31), but for the three that have none.
        let variable = matches!(
            format,
            3 | 5 | 7 | 9 | 13 | 15 | 17 | 19 | 21 | 23 | 25 | 27 | 29 | 31
        );
        let stops = match format {
            // A gradient's color line: the extend mode, then the count of its stops.
            4..=9 => be24(self.colr, offset + 1)
                .and_then(|line| be16(self.colr, offset + line + 1))
                .map_or(0, u64::from),
            _ => 0,
        };
        Walk {
            paints: 1,
            stops,
            deltas: if variable {
                PAINT_DELTAS + stops * STOP_DELTAS
            } else {
                0
            },
        }
    }

    /// What the paint at `offset` (of `format`) walks into as its child `index`; `None` past the
    /// last.
    fn child(&self, offset: usize, format: u8, index: u32) -> Option<Child> {
        let colr = self.colr;
        let at24 = |rel: usize| be24(colr, offset + rel).map(|o| Child::Paint(offset + o));
        match (format, index) {
            // PaintColrLayers: a run of the LayerList, which read-fonts stops at the first
            // index past the list, with an error. Without a LayerList there are no layers to walk.
            (1, _) if self.layer_list != 0 && index < u32::from(*colr.get(offset + 1)?) => {
                let layer = be32(colr, offset + 2)?.checked_add(index)?;
                if layer >= be32(colr, self.layer_list)? {
                    return None;
                }
                let at = be32(colr, self.layer_list + 4 + 4 * layer as usize)?;
                Some(Child::Paint(self.layer_list + at as usize))
            }
            // PaintColrGlyph: another base glyph's paint.
            (11, 0) => be16(colr, offset + 1).map(Child::Glyph),
            // PaintGlyph, every transform and PaintGlyph2 (a 24-bit glyph id): one child at
            // the first Offset24.
            (10 | 12..=31 | 33, 0) => at24(1),
            // PaintComposite: the backdrop, then the source.
            (32, 0) => at24(5),
            (32, 1) => at24(1),
            // Solids and gradients paint; their color lines are not paints.
            _ => None,
        }
    }
}

/// The offset of the record for `glyph` among `count` six-byte records at `records`, each
/// starting with its glyph id, found exactly as the standard library's `binary_search_by`,
/// which read-fonts searches the records with, finds it: that search keeps moving right past
/// equal ids, and on an unsorted list it lands wherever it lands, so any other search could
/// count one record and let read-fonts walk another.
fn find_record(colr: &[u8], records: usize, count: usize, glyph: u16) -> Option<usize> {
    let id = |i: usize| be16(colr, records + 6 * i);
    if count == 0 {
        return None;
    }
    let (mut size, mut base) = (count, 0);
    while size > 1 {
        let half = size / 2;
        let mid = base + half;
        if id(mid)? <= glyph {
            base = mid;
        }
        size -= half;
    }
    (id(base)? == glyph).then_some(records + 6 * base)
}

enum Child {
    Paint(usize),
    Glyph(u16),
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn be24(b: &[u8], at: usize) -> Option<usize> {
    let s = b.get(at..at.checked_add(3)?)?;
    Some(usize::from(s[0]) << 16 | usize::from(s[1]) << 8 | usize::from(s[2]))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests;
