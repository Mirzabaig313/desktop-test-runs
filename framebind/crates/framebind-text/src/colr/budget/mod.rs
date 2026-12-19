//! How many paints read-fonts' walk of a `COLR` glyph will visit, counted before the walk.
//!
//! A paint graph is a DAG: a `PaintComposite` can use one subtree as both its source and its
//! backdrop, and a `PaintColrLayers` can list the same layer 255 times. read-fonts walks it as
//! a tree, so a chain of 60 such nodes in a hostile or broken font is 2^60 visits. read-fonts
//! stops a walk at 16,384 paints, and that stop comes only after as many callbacks, each of
//! which can cost a pass over the glyph's pixels; the [`PaintSink`] callbacks have no way to
//! stop the walk sooner. So before the walk (and before the bounds pass, which walks the same
//! graph) this reads only the graph's structure, each distinct paint once, and adds up the
//! visits the walk would make. A glyph over [`MAX_PAINT_VISITS`] is not walked at all; it
//! falls back to its outline.
//!
//! A version 0 glyph's walk visits one paint per layer, and a base record may name 65,535
//! layers, each an outline read-fonts decodes: its layer count is held to the same budget.
//!
//! Counting reads the child offsets of each paint format and nothing else (no colors,
//! transforms or gradients), so it stays small next to a second, budgeted paint walker. Its
//! own cost is bounded too: it stops once it has looked at [`MAX_PAINT_VISITS`] edges, which
//! any graph within the budget has fewer of. It is conservative where it cannot be exact: a
//! cycle or a graph deeper than read-fonts' 64 levels (both of which read-fonts stops with an
//! error, and which no real font has) counts as over the budget. A glyph within the budget
//! therefore never meets read-fonts' own limits on nodes and depth; it can still meet a paint
//! read-fonts cannot read, which stops the walk with an error too.
//!
//! [`PaintSink`]: read_fonts::model::glyph::color::PaintSink

use std::collections::HashMap;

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

/// The number of paints the walk of `glyph` in the raw `COLR` table visits from `root`, at
/// most [`MAX_PAINT_VISITS`], or `None` when that is over the budget or cannot be counted
/// exactly enough (a cycle, or nesting past read-fonts' limit). A glyph the table does not
/// describe counts 0. A version 0 root counts one visit per layer.
pub(crate) fn visits(colr: &[u8], glyph: u16, root: Root) -> Option<u64> {
    let mut graph = Graph::new(colr);
    match root {
        Root::Graph => graph
            .base_paint(glyph)
            .map_or(Some(0), |paint| graph.paint(paint)),
        Root::Layers => graph.v0_layers(glyph).map_or(Some(0), |layers| {
            (layers <= MAX_PAINT_VISITS).then_some(layers)
        }),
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
    /// Visits under each paint offset already counted.
    memo: HashMap<usize, u64>,
    /// Visits for each glyph already counted (a PaintColrGlyph target).
    glyphs: HashMap<u16, u64>,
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
            memo: HashMap::new(),
            glyphs: HashMap::new(),
            path: Vec::new(),
            work: 0,
        }
    }

    /// Visits for painting `glyph`: its version 1 paint graph, else its version 0 layers.
    fn glyph(&mut self, glyph: u16) -> Option<u64> {
        if let Some(&n) = self.glyphs.get(&glyph) {
            return Some(n);
        }
        let n = match self.base_paint(glyph) {
            Some(paint) => self.paint(paint)?,
            // A version 0 record: one visit per layer, no nesting.
            None => self.v0_layers(glyph).unwrap_or(0),
        };
        self.glyphs.insert(glyph, n);
        Some(n)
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

    /// Visits under the paint at `offset`, itself included; 0 when there is no paint there.
    fn paint(&mut self, offset: usize) -> Option<u64> {
        let Some(format) = self.colr.get(offset).copied() else {
            return Some(0);
        };
        if let Some(&n) = self.memo.get(&offset) {
            return Some(n);
        }
        if self.path.contains(&offset) || self.path.len() >= MAX_NESTING {
            return None;
        }
        self.path.push(offset);
        let mut total: u64 = 1;
        for child in self.children(offset, format) {
            self.work += 1;
            if self.work > MAX_PAINT_VISITS {
                return None;
            }
            total = total.checked_add(match child {
                Child::Paint(at) => self.paint(at)?,
                Child::Glyph(g) => self.glyph(g)?,
            })?;
            if total > MAX_PAINT_VISITS {
                return None;
            }
        }
        self.path.pop();
        self.memo.insert(offset, total);
        Some(total)
    }

    /// What the paint at `offset` (of `format`) walks into, in order.
    fn children(&self, offset: usize, format: u8) -> Vec<Child> {
        let colr = self.colr;
        let at24 = |rel: usize| be24(colr, offset + rel).map(|o| Child::Paint(offset + o));
        match format {
            // PaintColrLayers: a run of the LayerList, which read-fonts stops at the first
            // index past the list, with an error.
            1 => {
                // Without a LayerList there are no layers to walk.
                if self.layer_list == 0 {
                    return Vec::new();
                }
                let (Some(n), Some(first)) = (colr.get(offset + 1), be32(colr, offset + 2)) else {
                    return Vec::new();
                };
                let len = be32(colr, self.layer_list).unwrap_or(0);
                (0..u32::from(*n))
                    .map_while(|i| first.checked_add(i).filter(|&k| k < len))
                    .map_while(|k| {
                        let o = be32(colr, self.layer_list + 4 + 4 * k as usize)?;
                        Some(Child::Paint(self.layer_list + o as usize))
                    })
                    .collect()
            }
            // PaintColrGlyph: another base glyph's paint.
            11 => be16(colr, offset + 1)
                .map(Child::Glyph)
                .into_iter()
                .collect(),
            // PaintGlyph, every transform and PaintGlyph2 (a 24-bit glyph id): one child at
            // the first Offset24.
            10 | 12..=31 | 33 => at24(1).into_iter().collect(),
            // PaintComposite: the backdrop, then the source.
            32 => [at24(5), at24(1)].into_iter().flatten().collect(),
            // Solids and gradients paint; their color lines are not paints.
            _ => Vec::new(),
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
