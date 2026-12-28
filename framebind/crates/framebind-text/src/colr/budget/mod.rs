//! Counts the paints that read-fonts' walk of a `COLR` glyph will visit, before the walk.
//!
//! A paint graph is a DAG that read-fonts walks as a tree: a `PaintComposite` can use one subtree
//! as both its source and its backdrop, so a chain of 60 such nodes takes 2^60 visits. read-fonts
//! stops at 16,384 paints, but each can cost a pass over the glyph's pixels, and a [`PaintSink`]
//! cannot stop the walk sooner. A glyph over [`MAX_PAINT_VISITS`] is not walked and falls back to
//! its outline.
//!
//! The count reads only the graph's structure and is itself bounded, since it stops after
//! [`MAX_PAINT_VISITS`] edges. A cycle, or a graph deeper than read-fonts follows, counts as over
//! the budget.
//!
//! [`PaintSink`]: read_fonts::model::glyph::color::PaintSink

use crate::font::{MAX_REGION_INDEXES, be16, be32};

/// Most paints one glyph's walk may visit. The Noto emoji in the test fixtures visit 7 to 69.
pub(crate) const MAX_PAINT_VISITS: u64 = 4096;

/// `read_fonts::limits::MAX_RECURSION_DEPTH`, past which read-fonts stops with an error.
const MAX_NESTING: usize = 64;

/// The record of a glyph that read-fonts paints. It takes the layers when the version 1 record is
/// missing or its paint does not read, so this must come from `ColorGlyph::version` and not from
/// the table.
#[derive(Clone, Copy)]
pub(super) enum Root {
    Graph,
    Layers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Walk {
    pub(crate) paints: u64,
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

    /// The [`Work`](crate::raster::work::Work) units of one walk, without the drawing. `colr` is
    /// the raw table, and `varies` says whether the font is at a location where deltas count.
    pub(super) fn work(self, colr: &[u8], varies: bool) -> u64 {
        const PAINT_WORK: u64 = 60;
        const STOP_WORK: u64 = 8;
        let delta = if varies { delta_work(colr) } else { 0 };
        (self.paints * PAINT_WORK)
            .saturating_add(self.stops.saturating_mul(STOP_WORK))
            .saturating_add(self.deltas.saturating_mul(delta))
    }
}

/// The work of one delta: a value for each region its row names (at most [`MAX_REGION_INDEXES`]),
/// and each axis of the regions whose scalars read-fonts does not keep.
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

/// Counts what the walk of `glyph` visits from `root`. `None` when it is over [`MAX_PAINT_VISITS`]
/// or cannot be counted (a cycle, or too deep). A glyph the table does not describe counts 0, and a
/// version 0 glyph one visit per layer.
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

/// Whether the raw `COLR` table has a record of either version for `glyph`, whether or not its
/// paint reads.
pub(super) fn has_record(colr: &[u8], glyph: u16) -> bool {
    let graph = Graph::new(colr);
    graph.base_paint(glyph).is_some() || graph.v0_layers(glyph).is_some()
}

struct Graph<'a> {
    colr: &'a [u8],
    /// Offsets of the BaseGlyphList and LayerList, 0 when absent.
    base_list: usize,
    layer_list: usize,
    /// The paints being counted, outermost first.
    path: Vec<usize>,
    work: u64,
}

impl<'a> Graph<'a> {
    fn new(colr: &'a [u8]) -> Self {
        // In a version 0 table those offsets are other data.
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

    /// The version 1 paint graph of `glyph`, else its version 0 layers.
    fn glyph(&mut self, glyph: u16) -> Option<Walk> {
        match self.base_paint(glyph) {
            Some(paint) => self.paint(paint),
            // One visit per layer, no nesting.
            None => Some(Walk {
                paints: self.v0_layers(glyph).unwrap_or(0),
                ..Walk::default()
            }),
        }
    }

    /// The paint offset of `glyph`'s BaseGlyphPaintRecord.
    fn base_paint(&self, glyph: u16) -> Option<usize> {
        if self.base_list == 0 {
            return None;
        }
        let count = be32(self.colr, self.base_list)? as usize;
        let at = find_record(self.colr, self.base_list + 4, count, glyph)?;
        Some(self.base_list + be32(self.colr, at + 2)? as usize)
    }

    /// The layer count of `glyph`'s version 0 BaseGlyphRecord.
    fn v0_layers(&self, glyph: u16) -> Option<u64> {
        let count = usize::from(be16(self.colr, 2)?);
        let records = be32(self.colr, 4)? as usize;
        let at = find_record(self.colr, records, count, glyph)?;
        be16(self.colr, at + 4).map(u64::from)
    }

    /// The walk under the paint at `offset`, itself included. Empty when there is no paint there.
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

    /// The paint at `offset` without its children.
    fn alone(&self, offset: usize, format: u8) -> Walk {
        /// A transform's six numbers, or a gradient's geometry.
        const PAINT_DELTAS: u64 = 6;
        /// A stop's offset and alpha.
        const STOP_DELTAS: u64 = 2;
        // The variable form of a paint is the odd format after it.
        let variable = matches!(
            format,
            3 | 5 | 7 | 9 | 13 | 15 | 17 | 19 | 21 | 23 | 25 | 27 | 29 | 31
        );
        let stops = match format {
            // A colour line is the extend mode, then the count of its stops.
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

    /// Child `index` of the paint at `offset`, or `None` past the last.
    fn child(&self, offset: usize, format: u8, index: u32) -> Option<Child> {
        let colr = self.colr;
        let at24 = |rel: usize| be24(colr, offset + rel).map(|o| Child::Paint(offset + o));
        match (format, index) {
            // PaintColrLayers: a run of the LayerList. read-fonts stops with an error at the first
            // index past the list.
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
            // PaintGlyph, the transforms and PaintGlyph2 have one child, at the first Offset24.
            (10 | 12..=31 | 33, 0) => at24(1),
            // PaintComposite: the backdrop, then the source.
            (32, 0) => at24(5),
            (32, 1) => at24(1),
            // Solids and gradients have no children.
            _ => None,
        }
    }
}

/// The offset of `glyph`'s record among `count` six-byte records. This must land where the standard
/// library's `binary_search_by` does, which read-fonts uses: on duplicate or unsorted ids another
/// search could count one record while read-fonts walks another.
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

fn be24(b: &[u8], at: usize) -> Option<usize> {
    let s = b.get(at..at.checked_add(3)?)?;
    Some(usize::from(s[0]) << 16 | usize::from(s[1]) << 8 | usize::from(s[2]))
}

#[cfg(test)]
mod tests;
