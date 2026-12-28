//! Line breaking and measured layout.

use std::collections::HashMap;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use crate::fallback::{Carry, FontCollection, is_emoji_cluster, is_neutral, script_settled_from};
use crate::font::Font;
use crate::shape::{
    Around, MAX_CONTEXT_CHARS, Run, RunGlyph, ShapeConfig, ShapedGlyph, Shaper, ZERO_GLYPH,
    shape_text, shape_text_after,
};
use unicode_linebreak::{BreakOpportunity, linebreaks};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};
use zeroize::Zeroize;

mod wipe;

#[cfg(test)]
pub(crate) use wipe::list_wipes;
use wipe::{reserve_entries, retain_wiping};
pub(crate) use wipe::{reserve_wiped, wipe_vec};

/// Text style for [`crate::TextPainter::layout`].
///
/// Build one with [`TextStyle::new`] or [`TextStyle::default`] and the `with_` methods.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextStyle {
    /// The font size in px. A UI layer that works in logical units scales it first. A size over
    /// 8,192 counts as 8,192. One that is not finite or not positive gives a layout with no lines.
    pub size: f32,
    /// Line height as a multiple of `size`, held to 0.5..=10. NaN and negative values count as 1.
    pub line_height: f32,
    /// Cut the text after this many lines with an ellipsis. `None` for no limit.
    pub max_lines: Option<u32>,
    /// Lay the text out for editing: a trailing hard break adds an empty last line for the caret,
    /// and `max_lines` is ignored.
    pub editable: bool,
    /// The text is a secret, such as a revealed password or a recovery code.
    ///
    /// The painter does not cache it, does not send it to the font reading thread, and evicts what
    /// an earlier plain layout of the same text cached. The [`TextLayout`] and the painter's
    /// working copies are wiped. Every layout shapes the whole text again.
    ///
    /// Some copies rely on a global allocator that zeroes what it frees: internals of the shaper,
    /// blocks that a growing list leaves, and the working lists of a layout that panics. The size
    /// of freed blocks still shows the text's length. Layouts made before the text was marked
    /// sensitive are not wiped.
    ///
    /// Text that is not sensitive stays cached until [`crate::TextPainter::clear_text_caches`].
    pub sensitive: bool,
    /// The font weight as in CSS and OpenType (400 regular, 700 bold), held to 1..=1000. A face
    /// with a `wght` axis is set to it. Any other face is drawn emboldened when the weight is at
    /// least 600 and at least 200 above the face's own. Colour glyphs never change.
    pub weight: u16,
}

impl TextStyle {
    /// The [default](TextStyle::default) style at `size`.
    #[must_use]
    pub fn new(size: f32) -> Self {
        TextStyle {
            size,
            ..TextStyle::default()
        }
    }

    /// Sets [`TextStyle::size`].
    #[must_use]
    pub fn with_size(self, size: f32) -> Self {
        TextStyle { size, ..self }
    }

    /// Sets [`TextStyle::line_height`].
    #[must_use]
    pub fn with_line_height(self, line_height: f32) -> Self {
        TextStyle {
            line_height,
            ..self
        }
    }

    /// Sets [`TextStyle::max_lines`].
    #[must_use]
    pub fn with_max_lines(self, max_lines: Option<u32>) -> Self {
        TextStyle { max_lines, ..self }
    }

    /// Sets [`TextStyle::editable`].
    #[must_use]
    pub fn with_editable(self, editable: bool) -> Self {
        TextStyle { editable, ..self }
    }

    /// Sets [`TextStyle::sensitive`].
    #[must_use]
    pub fn with_sensitive(self, sensitive: bool) -> Self {
        TextStyle { sensitive, ..self }
    }

    /// Sets [`TextStyle::weight`].
    #[must_use]
    pub fn with_weight(self, weight: u16) -> Self {
        TextStyle { weight, ..self }
    }
}

impl Default for TextStyle {
    /// 16 px, line height 1.3, no line limit.
    fn default() -> Self {
        TextStyle {
            size: 16.0,
            line_height: 1.3,
            max_lines: None,
            editable: false,
            sensitive: false,
            weight: crate::weight::REGULAR,
        }
    }
}

/// One laid-out line. `Debug` prints no field, because they all map back to the text.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct TextLine {
    /// Byte range in the source text, without the hard-break character and without an ellipsis.
    pub range: Range<usize>,
    /// Width without trailing spaces.
    pub width: f32,
    /// Distance from the top of the layout to this line's baseline.
    pub baseline: f32,
    /// Glyphs with x relative to the line start and y relative to the baseline.
    pub glyphs: Vec<ShapedGlyph>,
    /// Caret stops: a byte offset and its x relative to the line start, one for every grapheme
    /// boundary from `range.start` to `range.end` inclusive. A boundary inside a ligature has no
    /// stop. On a soft-wrapped line the last stop has the same offset as the next line's first.
    pub carets: Vec<(usize, f32)>,
}

/// Measured, wrapped text, in px.
///
/// A layout of [`TextStyle::sensitive`] text wipes itself on drop, and so does each clone. Values
/// that a caller clones or takes out of it are the caller's to wipe. Because of the `Drop`, a field
/// cannot be moved out of a layout: clone it, or use `std::mem::take`.
///
/// `Debug` prints counts and sizes, and for a sensitive layout only its style.
#[derive(Clone, PartialEq)]
pub struct TextLayout {
    /// The lines, top to bottom. An empty text is one empty line.
    pub lines: Vec<TextLine>,
    /// The widest line's width, without trailing spaces and with any ellipsis.
    pub width: f32,
    /// The number of lines × [`TextLayout::line_px`].
    pub height: f32,
    /// The text was cut at [`TextStyle::max_lines`] and ends in an ellipsis.
    pub truncated: bool,
    /// Height of one line box.
    pub line_px: f32,
    pub(crate) px: f32,
    pub(crate) weight: u16,
    /// Wiped on drop.
    sensitive: bool,
}

impl Drop for TextLayout {
    fn drop(&mut self) {
        if self.sensitive {
            self.wipe();
        }
    }
}

impl fmt::Debug for TextLayout {
    /// The counts and the width of a sensitive layout measure the secret, so they are left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("TextLayout");
        if self.sensitive {
            return s
                .field("sensitive", &true)
                .field("line_px", &self.line_px)
                .field("px", &self.px)
                .field("weight", &self.weight)
                .finish_non_exhaustive();
        }
        let glyphs: usize = self.lines.iter().map(|l| l.glyphs.len()).sum();
        let carets: usize = self.lines.iter().map(|l| l.carets.len()).sum();
        s.field("lines", &self.lines.len())
            .field("glyphs", &glyphs)
            .field("carets", &carets)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("truncated", &self.truncated)
            .field("line_px", &self.line_px)
            .field("px", &self.px)
            .field("weight", &self.weight)
            .field("sensitive", &false)
            .finish()
    }
}

impl fmt::Debug for TextLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextLine").finish_non_exhaustive()
    }
}

impl fmt::Debug for CaretBox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CaretBox").finish_non_exhaustive()
    }
}

/// A caret's box in layout px, from [`TextLayout::caret`]. `Debug` prints no field, because the
/// caret's x measures the text before it.
#[derive(Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct CaretBox {
    /// The caret's x, from the layout's left edge.
    pub x: f32,
    /// The top of the caret's line, from the layout's top.
    pub top: f32,
    /// The bottom of the caret's line, from the layout's top.
    pub bottom: f32,
    /// The index of the caret's line in [`TextLayout::lines`].
    pub line: usize,
}

impl TextLayout {
    /// Pixel size the glyphs were shaped at, after clamping.
    pub fn px(&self) -> f32 {
        self.px
    }

    /// Weight the glyphs were shaped at, after clamping.
    pub fn weight(&self) -> u16 {
        self.weight
    }

    /// Byte range of `line`, clamped to the last line. Empty for a layout without lines.
    pub fn line_range(&self, line: usize) -> Range<usize> {
        self.lines
            .get(line.min(self.lines.len().saturating_sub(1)))
            .map_or(0..0, |l| l.range.clone())
    }

    /// Where the caret at `byte` is drawn. A byte between stops rounds down. A byte at a soft wrap
    /// belongs to the start of the next line, and a byte past the end acts as the end.
    pub fn caret(&self, byte: usize) -> CaretBox {
        let Some(last) = self.lines.last() else {
            return CaretBox {
                x: 0.0,
                top: 0.0,
                bottom: 0.0,
                line: 0,
            };
        };
        let byte = byte.min(last.range.end);
        let line = self
            .lines
            .partition_point(|l| l.range.start <= byte)
            .saturating_sub(1);
        let top = line as f32 * self.line_px;
        CaretBox {
            x: stop_x(&self.lines[line], byte),
            top,
            bottom: top + self.line_px,
            line,
        }
    }

    /// The byte offset nearest to the point (`x`, `y`) in layout px. `y` picks the line, clamped to
    /// the first and last, and `x` the nearest stop on it. A tap past the end of a soft-wrapped
    /// line stays on that line.
    pub fn offset_at(&self, x: f32, y: f32) -> usize {
        if self.lines.is_empty() {
            return 0;
        }
        let row = self.row_at(y);
        let line = &self.lines[row];
        // The last stop of a soft-wrapped line is also the next line's first.
        let soft = self
            .lines
            .get(row + 1)
            .is_some_and(|n| n.range.start == line.range.end);
        let keep = line.carets.len() - usize::from(soft && line.carets.len() > 1);
        let stops = &line.carets[..keep];
        // An infinite x would be equally far from all stops.
        let (lo, hi) = stops
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &(_, sx)| {
                (lo.min(sx), hi.max(sx))
            });
        let x = if x.is_nan() { 0.0 } else { x.max(lo).min(hi) };
        let mut best = (line.range.start, f32::INFINITY);
        for &(byte, sx) in stops {
            let d = (sx - x).abs();
            if d < best.1 {
                best = (byte, d);
            }
        }
        best.0
    }

    /// The line under `y`. Without a usable line height, the line whose baseline is nearest. NaN
    /// picks the first line.
    fn row_at(&self, y: f32) -> usize {
        let last = self.lines.len() - 1;
        if self.line_px > 0.0 && self.line_px.is_finite() {
            // The cast saturates and maps NaN and negatives to 0.
            return ((y / self.line_px).floor() as usize).min(last);
        }
        if y.is_nan() {
            return 0;
        }
        let y = y.clamp(-f32::MAX, f32::MAX);
        let mut best = (0, f32::INFINITY);
        for (i, l) in self.lines.iter().enumerate() {
            let d = (l.baseline - y).abs();
            if d < best.1 {
                best = (i, d);
            }
        }
        best.0
    }

    /// Selection boxes for `range` as `[x, y, w, h]`, one per line it touches, as tall as the line
    /// box. A line whose hard break is selected is a quarter em wider, so an empty line still
    /// shows.
    pub fn selection_rects(&self, range: Range<usize>) -> Vec<[f32; 4]> {
        let mut out = Vec::new();
        for (i, line) in self.lines.iter().enumerate() {
            let lo = range.start.max(line.range.start);
            let hi = range.end.min(line.range.end);
            let next_start = self.lines.get(i + 1).map(|n| n.range.start);
            let hard_break = next_start.is_some_and(|n| n > line.range.end)
                && range.start <= line.range.end
                && range.end > line.range.end;
            if lo >= hi && !hard_break {
                continue;
            }
            let x0 = stop_x(line, lo);
            let x1 = if hi > lo { stop_x(line, hi) } else { x0 };
            let extra = if hard_break { self.px * 0.25 } else { 0.0 };
            out.push([x0, i as f32 * self.line_px, x1 - x0 + extra, self.line_px]);
        }
        out
    }

    /// Overwrites what maps back to the text. Allocates nothing.
    fn wipe(&mut self) {
        for line in &mut self.lines {
            line.range = 0..0;
            line.width = 0.0;
            line.baseline = 0.0;
            wipe_vec(&mut line.glyphs, ZERO_GLYPH);
            wipe_vec(&mut line.carets, (0, 0.0));
        }
        self.width = 0.0;
        self.height = 0.0;
        self.truncated = false;
        // Layout only pushes lines, so the room past the end never held one.
        zeroize::optimization_barrier(self.lines.as_slice());
        zeroize::optimization_barrier(&*self);
        #[cfg(test)]
        count_wipe(Wiped::Layout);
    }
}

/// x of the last caret stop at or before `byte`, or of the first stop.
fn stop_x(line: &TextLine, byte: usize) -> f32 {
    let i = line.carets.partition_point(|&(b, _)| b <= byte);
    line.carets
        .get(i.saturating_sub(1))
        .map_or(0.0, |&(_, x)| x)
}

const MAX_PX: f32 = 8192.0;
const MAX_LINE_HEIGHT: f32 = 10.0;
/// Lines overlap too much to read below this. At 0 they would share one baseline, and a tap could
/// reach only the first.
const MIN_LINE_HEIGHT: f32 = 0.5;
const ELLIPSIS: &str = "\u{2026}";

/// What shaping depends on besides the text. A new style field that changes shaping must be added
/// here, because this is part of the cache key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ShapeKey {
    px: u32,
    weight: u16,
}

impl ShapeKey {
    /// `None` for a style that lays out nothing.
    fn of(style: &TextStyle) -> Option<ShapeKey> {
        (style.size.is_finite() && style.size > 0.0).then(|| ShapeKey {
            px: style.size.min(MAX_PX).to_bits(),
            weight: crate::weight::clamp(style.weight),
        })
    }

    fn px(self) -> f32 {
        f32::from_bits(self.px)
    }

    fn weight(self) -> u16 {
        self.weight
    }
}

/// Lays `text` out in lines of at most `max_width` px.
///
/// The text is split into paragraphs at the mandatory breaks of UAX #14. Each is shaped once and
/// its clusters turned into an x position for every grapheme boundary. Lines are chosen greedily
/// over those positions, so no break candidate causes a reshape. Changes in kerning or ligatures
/// across a line end are ignored.
///
/// Shaped paragraphs are cached, and one over [`CHUNK_BYTES`] is shaped in chunks ([`chunk_ends`]),
/// so an edit in a long note shapes little again. `frame` is the caller's frame count, which the
/// cache uses to spare recent entries.
///
/// Right-to-left text is shaped but laid out left to right. A trailing hard break adds no empty
/// line unless the style is editable.
pub(crate) fn layout(
    fonts: &mut FontCollection,
    shaper: &mut Shaper,
    cache: &mut ParaCache,
    frame: u64,
    text: &str,
    style: &TextStyle,
    max_width: Option<f32>,
) -> TextLayout {
    let mut out = TextLayout {
        lines: Vec::new(),
        width: 0.0,
        height: 0.0,
        truncated: false,
        line_px: 0.0,
        px: 0.0,
        weight: crate::weight::REGULAR,
        sensitive: style.sensitive,
    };
    let Some(shape) = ShapeKey::of(style) else {
        return out;
    };
    let px = shape.px();
    out.px = px;
    out.weight = shape.weight();
    let line_height = if style.line_height.is_finite() && style.line_height >= 0.0 {
        style.line_height.clamp(MIN_LINE_HEIGHT, MAX_LINE_HEIGHT)
    } else {
        1.0
    };
    let limit = match max_width {
        Some(w) if !w.is_nan() => w.max(0.0),
        _ => f32::INFINITY,
    };
    // Line metrics come from the primary font, so lines keep one height whatever falls back. A
    // panic while reading them retires the font, as in shaping.
    let was_retired = fonts.primary().is_retired();
    let metrics = Metrics::new(fonts.primary(), px, px * line_height);
    if !was_retired && fonts.primary().is_retired() {
        fonts.note_retired();
    }
    let max_lines = if style.editable {
        None
    } else {
        style.max_lines.map(|n| n.max(1) as usize)
    };

    cache.tick = frame;
    cache.seq += 1;
    fonts.set_sensitive(style.sensitive);
    // A sensitive text has its own buffer, so the kept one never holds its glyphs.
    let mut own = None;
    let shaper = if style.sensitive {
        own.insert(Shaper::sensitive())
    } else {
        shaper
    };
    let mut ctx = Ctx {
        fonts,
        shaper,
        cache,
        text,
        editable: style.editable,
        sensitive: style.sensitive,
        shape,
        px,
        limit,
        max_lines,
        metrics,
        ellipsis: None,
        out,
    };
    ctx.run();
    ctx.fonts.set_sensitive(false);
    ctx.cache.trim();
    let line_px = ctx.metrics.line_px;
    let mut out = ctx.out;
    out.width = out.lines.iter().map(|l| l.width).fold(0.0, f32::max);
    out.height = out.lines.len() as f32 * line_px;
    out.line_px = line_px;
    out
}

/// Most grapheme boundaries and glyphs that [`ParaCache`] keeps from earlier frames, about 14 MB.
/// What the current frame used is kept up to twice that, and what the latest layout used always.
const MAX_CACHED_BOUNDS: usize = 256 * 1024;

/// A longer paragraph is shaped in chunks of about this size (see [`chunk_ends`]).
const CHUNK_BYTES: usize = 4096;

/// What a cache entry holds: a paragraph, keyed by its text with its hard break, or the shaped run
/// of one chunk of a long paragraph. A chunk's key has the text and context of [`chunk_key`] and
/// the carry of the chunk before it, which its fonts and scripts depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Paragraph,
    Chunk {
        ends_paragraph: bool,
        carry: Carry,
        context: (usize, usize),
    },
}

impl Kind {
    /// The part of the kind that is hashed. The size, weight and carry are left out, so that
    /// [`ParaCache::evict`] finds every entry of a text in one bucket.
    fn bucket(self) -> (bool, bool) {
        match self {
            Kind::Paragraph => (false, false),
            Kind::Chunk { ends_paragraph, .. } => (true, ends_paragraph),
        }
    }
}

enum Shaped {
    Para(Arc<Para>),
    /// A chunk's run and the carry for the next chunk.
    Run(Arc<Run>, Carry),
}

impl Shaped {
    /// Its size against [`MAX_CACHED_BOUNDS`].
    fn size(&self) -> usize {
        match self {
            Shaped::Para(p) => p.bounds.len(),
            Shaped::Run(r, _) => r.glyphs.len(),
        }
    }
}

/// Shaped paragraphs and chunks, by their text, [`ShapeKey`] and [`Kind`]. A cached paragraph
/// serves any width. A change of fonts clears the cache.
///
/// It holds the text of what was laid out, so it never gets [`TextStyle::sensitive`] text, and it
/// wipes what it drops.
pub(crate) struct ParaCache {
    /// By a hash of the key. A bucket holds the entries whose hashes collide.
    entries: HashMap<u64, Vec<Cached>>,
    /// The current frame. An entry's `used` is the frame that last used it.
    tick: u64,
    /// Counts layouts. An entry's `used_seq` is the layout that last used it.
    seq: u64,
    size: usize,
    /// [`CHUNK_BYTES`], except in tests.
    chunk_bytes: usize,
}

impl Default for ParaCache {
    fn default() -> Self {
        ParaCache {
            entries: HashMap::new(),
            tick: 0,
            seq: 0,
            size: 0,
            chunk_bytes: CHUNK_BYTES,
        }
    }
}

struct Cached {
    text: Box<str>,
    shape: ShapeKey,
    kind: Kind,
    value: Shaped,
    used: u64,
    used_seq: u64,
}

impl Drop for Cached {
    /// Wipes the copy of the text, and the paragraph or run when no layout is still using it.
    fn drop(&mut self) {
        std::mem::take(&mut self.text).into_string().zeroize();
        match &mut self.value {
            Shaped::Para(p) => {
                if let Some(p) = Arc::get_mut(p) {
                    p.wipe();
                }
            }
            Shaped::Run(r, carry) => {
                if let Some(r) = Arc::get_mut(r) {
                    r.wipe();
                }
                carry.wipe();
            }
        }
        // A `Paragraph` keeps stale bytes of a `Chunk` in its padding. Writing a chunk first and
        // wiping its carry leaves none.
        self.kind = Kind::Chunk {
            ends_paragraph: false,
            carry: Carry::default(),
            context: (0, 0),
        };
        if let Kind::Chunk { carry, .. } = &mut self.kind {
            carry.wipe();
        }
        zeroize::optimization_barrier(&self.kind);
        self.kind = Kind::Paragraph;
        zeroize::optimization_barrier(&self.value);
    }
}

impl ParaCache {
    pub(crate) fn len(&self) -> usize {
        self.entries.values().map(Vec::len).sum()
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.size = 0;
    }

    /// Also frees the table, because a cleared one keeps the hash of every text it held, which can
    /// identify a short text.
    pub(crate) fn forget(&mut self) {
        drop(std::mem::take(&mut self.entries));
        self.size = 0;
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.size == 0
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.entries.capacity()
    }

    #[cfg(test)]
    pub(crate) fn set_chunk_bytes(&mut self, bytes: usize) {
        self.chunk_bytes = bytes;
    }

    /// The bucket of `text` laid out as `kind` (see [`Kind::bucket`]).
    fn key(text: &str, kind: Kind) -> u64 {
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        kind.bucket().hash(&mut h);
        h.finish()
    }

    /// Drops, and so wipes, every entry of `text` at any size, weight or carry.
    fn evict(&mut self, text: &str, kind: Kind) {
        let key = ParaCache::key(text, kind);
        let Some(bucket) = self.entries.get_mut(&key) else {
            return;
        };
        let size = &mut self.size;
        retain_wiping(bucket, |c| {
            let same = *c.text == *text && c.kind.bucket() == kind.bucket();
            if same {
                *size -= c.value.size();
            }
            !same
        });
        if bucket.is_empty() {
            self.entries.remove(&key);
        }
    }

    fn find(&mut self, text: &str, shape: ShapeKey, kind: Kind) -> Option<&Shaped> {
        let (tick, seq) = (self.tick, self.seq);
        let entry = self
            .entries
            .get_mut(&ParaCache::key(text, kind))?
            .iter_mut()
            .find(|c| c.shape == shape && c.kind == kind && *c.text == *text)?;
        entry.used = tick;
        entry.used_seq = seq;
        Some(&entry.value)
    }

    fn para(&mut self, text: &str, shape: ShapeKey) -> Option<Arc<Para>> {
        match self.find(text, shape, Kind::Paragraph)? {
            Shaped::Para(p) => Some(Arc::clone(p)),
            Shaped::Run(..) => None,
        }
    }

    fn run(&mut self, text: &str, shape: ShapeKey, kind: Kind) -> Option<(Arc<Run>, Carry)> {
        match self.find(text, shape, kind)? {
            Shaped::Run(r, after) => Some((Arc::clone(r), *after)),
            Shaped::Para(_) => None,
        }
    }

    fn insert(&mut self, text: &str, shape: ShapeKey, kind: Kind, value: Shaped) {
        self.size += value.size();
        let bucket = self.entries.entry(ParaCache::key(text, kind)).or_default();
        reserve_entries(bucket, 1);
        bucket.push(Cached {
            text: text.into(),
            shape,
            kind,
            value,
            used: self.tick,
            used_seq: self.seq,
        });
    }

    /// Over [`MAX_CACHED_BOUNDS`], drops the least recently used entries down to three quarters of
    /// it, but none of the current frame. If those alone come to more than twice the bound, only
    /// the latest layout's are kept.
    fn trim(&mut self) {
        if self.size <= MAX_CACHED_BOUNDS {
            return;
        }
        let mut old: Vec<(u64, usize)> = self
            .entries
            .values()
            .flatten()
            .filter(|c| c.used < self.tick)
            .map(|c| (c.used, c.value.size()))
            .collect();
        old.sort_unstable();
        let (mut size, mut cutoff) = (self.size, 0);
        for (used, n) in old {
            if size <= MAX_CACHED_BOUNDS / 4 * 3 {
                break;
            }
            size -= n;
            cutoff = used + 1;
        }
        self.retain(|c| c.used >= cutoff);
        if self.size > 2 * MAX_CACHED_BOUNDS {
            let seq = self.seq;
            self.retain(|c| c.used_seq == seq);
        }
    }

    fn retain(&mut self, keep: impl Fn(&Cached) -> bool) {
        self.entries.retain(|_, bucket| {
            retain_wiping(bucket, &keep);
            !bucket.is_empty()
        });
        let entries = self.entries.values().flatten();
        self.size = entries.map(|c| c.value.size()).sum();
    }
}

struct Metrics {
    line_px: f32,
    /// Baseline offset from the top of a line box (half-leading plus ascent).
    baseline: f32,
}

impl Metrics {
    fn new(font: &Font, px: f32, line_px: f32) -> Metrics {
        let (ascent, descent) = match font.call(vertical_metrics).flatten() {
            Some((ascender, descender, upem)) => {
                let k = px / f32::from(upem);
                (f32::from(ascender) * k, -f32::from(descender) * k)
            }
            None => (px * 0.8, px * 0.2),
        };
        let half_leading = (line_px - (ascent + descent)) / 2.0;
        Metrics {
            line_px,
            baseline: half_leading + ascent,
        }
    }
}

/// The font's ascender, descender and units per em:
/// - the `OS/2` typographic values, when `USE_TYPO_METRICS` is set in version 4 or later;
/// - else those of `hhea`. Where one is 0, the `OS/2` typographic value, and where that is 0 too,
///   the Windows value.
///
/// `None` when `hhea` cannot be read or the units per em are unusable.
fn vertical_metrics(font: &read_fonts::model::Font) -> Option<(i16, i16, u16)> {
    use read_fonts::TableProvider;
    use read_fonts::tables::os2::SelectionFlags;
    let tables = font.tables();
    let upem = crate::font::units_per_em(font)?;
    let hhea = tables.hhea().ok()?;
    let os2 = crate::font::os2(font);
    if let Some(os2) = &os2
        && os2.version() >= 4
        && os2
            .fs_selection()
            .contains(SelectionFlags::USE_TYPO_METRICS)
    {
        return Some((os2.s_typo_ascender(), os2.s_typo_descender(), upem));
    }
    let pick = |hhea: i16, typo: fn(&read_fonts::tables::os2::Os2) -> i16, win: i16| match &os2 {
        Some(os2) if hhea == 0 => match typo(os2) {
            0 => win,
            typo => typo,
        },
        _ => hhea,
    };
    let win_ascent = os2.as_ref().map_or(0, |os2| os2.us_win_ascent() as i16);
    let win_descent = os2
        .as_ref()
        .map_or(0, |os2| (os2.us_win_descent() as i16).wrapping_neg());
    let ascender = pick(
        hhea.ascender().to_i16(),
        |o| o.s_typo_ascender(),
        win_ascent,
    );
    let descender = pick(
        hhea.descender().to_i16(),
        |o| o.s_typo_descender(),
        win_descent,
    );
    Some((ascender, descender, upem))
}

/// One shaped paragraph. `bounds` are its grapheme boundaries, in bytes from the paragraph's start,
/// and the other lists have the same indices. Nothing depends on where the paragraph sits in the
/// text, so [`ParaCache`] can share it.
pub(crate) struct Para {
    run: Run,
    bounds: Vec<usize>,
    xs: Vec<f32>,
    /// Boundary index after dropping trailing white space.
    trimmed: Vec<usize>,
    /// UAX #14 break opportunity at this boundary. The paragraph end always is one.
    can_break: Vec<bool>,
    /// Never cached, and wiped on drop.
    sensitive: bool,
}

impl Para {
    /// `allowed` holds the break opportunities of `slice`. With `sensitive`, the working lists are
    /// wiped.
    fn from_run(run: Run, slice: &str, mut allowed: Vec<usize>, sensitive: bool) -> Para {
        let mut graphemes: Vec<usize> = slice.grapheme_indices(true).map(|(i, _)| i).collect();
        let mut clusters: Vec<usize> = run.glyphs.iter().map(|g| g.cluster).collect();
        let mut bounds = break_positions(&graphemes, &clusters);
        bounds.push(slice.len());
        let mut blank: Vec<bool> = bounds
            .windows(2)
            .map(|w| slice[w[0]..w[1]].chars().all(char::is_whitespace))
            .collect();
        let mut trimmed = Vec::with_capacity(bounds.len());
        let mut can_break = Vec::with_capacity(bounds.len());
        let mut xs = Vec::with_capacity(bounds.len());
        let mut a = 0;
        for (i, &b) in bounds.iter().enumerate() {
            trimmed.push(if i > 0 && blank[i - 1] {
                trimmed[i - 1]
            } else {
                i
            });
            while a < allowed.len() && allowed[a] < b {
                a += 1;
            }
            can_break.push(i + 1 == bounds.len() || allowed.get(a) == Some(&b));
            xs.push(x_at(&run, b));
        }
        if sensitive {
            wipe_vec(&mut allowed, 0);
            wipe_vec(&mut graphemes, 0);
            wipe_vec(&mut clusters, 0);
            wipe_vec(&mut blank, false);
        }
        Para {
            run,
            bounds,
            xs,
            trimmed,
            can_break,
            sensitive,
        }
    }

    /// Overwrites everything that maps back to the text. Allocates nothing.
    fn wipe(&mut self) {
        self.run.wipe();
        wipe_vec(&mut self.bounds, 0);
        wipe_vec(&mut self.xs, 0.0);
        wipe_vec(&mut self.trimmed, 0);
        wipe_vec(&mut self.can_break, false);
        #[cfg(test)]
        count_wipe(Wiped::Para);
    }
}

impl Drop for Para {
    fn drop(&mut self) {
        if self.sensitive {
            self.wipe();
        }
    }
}

struct Ctx<'a> {
    fonts: &'a mut FontCollection,
    shaper: &'a mut Shaper,
    cache: &'a mut ParaCache,
    text: &'a str,
    editable: bool,
    /// Keep nothing of the text (see [`TextStyle::sensitive`]).
    sensitive: bool,
    shape: ShapeKey,
    px: f32,
    limit: f32,
    max_lines: Option<usize>,
    metrics: Metrics,
    ellipsis: Option<Run>,
    /// Lines go straight into the layout, so a panic drops a sensitive one with its wipe.
    out: TextLayout,
}

impl Ctx<'_> {
    fn run(&mut self) {
        let text = self.text;
        if text.is_empty() {
            let para = self.para(0, 0, 0);
            self.push_line(&para, 0, 0, 0, None);
            return;
        }
        let mut start = 0;
        for next in paragraph_ends(text) {
            let end = next - terminator_len(&text[start..next]);
            let para = self.para(start, end, next);
            if self.layout_para(&para, start, next) {
                return;
            }
            start = next;
        }
        // A caret after a final hard break needs a line of its own.
        if self.editable && start == text.len() && terminator_len(text) > 0 {
            let para = self.para(start, start, start);
            self.push_line(&para, start, 0, 0, None);
        }
    }

    /// The paragraph `start..end`, whose hard break ends at `next`, from the cache or newly shaped.
    fn para(&mut self, start: usize, end: usize, next: usize) -> Arc<Para> {
        // Break opportunities depend on the hard break, so it is part of the key.
        let whole = &self.text[start..next];
        if self.sensitive {
            // A plain layout may have cached this text before it turned secret.
            self.cache.evict(whole, Kind::Paragraph);
        } else if let Some(para) = self.cache.para(whole, self.shape) {
            return para;
        }
        let slice = &self.text[start..end];
        // UAX #14 starts afresh after a mandatory break, so the paragraph's own text is enough.
        let allowed: Vec<usize> = linebreaks(whole)
            .filter(|&(_, op)| op == BreakOpportunity::Allowed)
            .map(|(i, _)| i)
            .collect();
        let run = if slice.len() > self.cache.chunk_bytes {
            self.shape_chunked(slice, &allowed)
        } else {
            self.shape(slice, Carry::default(), (true, true), Around::default())
                .0
        };
        let para = Arc::new(Para::from_run(run, slice, allowed, self.sensitive));
        if !self.sensitive {
            let value = Shaped::Para(Arc::clone(&para));
            self.cache.insert(whole, self.shape, Kind::Paragraph, value);
        }
        para
    }

    /// Shapes a paragraph, or a chunk of one. `(starts, ends)` say whether the text starts and ends
    /// its paragraph.
    fn shape(
        &mut self,
        text: &str,
        carry: Carry,
        (starts, ends): (bool, bool),
        around: Around<'_>,
    ) -> (Run, Carry) {
        #[cfg(test)]
        {
            self.fonts.paragraphs_shaped += 1;
        }
        let config = ShapeConfig {
            starts_paragraph: starts,
            ends_paragraph: ends,
            ..ShapeConfig::paragraph(self.px, self.shape.weight(), true)
        };
        shape_text_after(self.fonts, self.shaper, text, config, carry, around)
    }

    /// Shapes a long paragraph chunk by chunk, each from the cache when it is there, and joins the
    /// runs.
    fn shape_chunked(&mut self, slice: &str, allowed: &[usize]) -> Run {
        let ends = chunk_ends(slice, allowed, self.cache.chunk_bytes);
        let mut out = Run {
            glyphs: Vec::new(),
            advance: 0.0,
        };
        let mut start = 0;
        let mut carry = Carry::default();
        for (k, &end) in ends.iter().enumerate() {
            let piece = &slice[start..end];
            let (key, context) = chunk_key(slice, start, end);
            let kind = Kind::Chunk {
                ends_paragraph: k + 1 == ends.len(),
                carry,
                context,
            };
            let cached = if self.sensitive {
                // As for a whole paragraph.
                self.cache.evict(key, kind);
                None
            } else {
                self.cache.run(key, self.shape, kind)
            };
            let mut run = match cached {
                Some((run, after)) => {
                    carry = after;
                    run
                }
                None => {
                    // The cache key needs no flag for the first chunk. A later one starts at a
                    // cluster boundary after other text, never with a combining mark that would get
                    // a dotted circle.
                    let edges = (k == 0, k + 1 == ends.len());
                    let around = Around {
                        before: &slice[..start],
                        after: &slice[end..],
                    };
                    let (run, after) = self.shape(piece, carry, edges, around);
                    let run = Arc::new(run);
                    if !self.sensitive {
                        let value = Shaped::Run(Arc::clone(&run), after);
                        self.cache.insert(key, self.shape, kind, value);
                    }
                    carry = after;
                    run
                }
            };
            let x0 = out.advance;
            out.glyphs.extend(run.glyphs.iter().map(|g| RunGlyph {
                glyph: ShapedGlyph {
                    x: g.glyph.x + x0,
                    ..g.glyph
                },
                cluster: g.cluster + start,
                pen_x: g.pen_x + x0,
            }));
            out.advance += run.advance;
            if self.sensitive {
                // A sensitive chunk is never cached, so this is its only handle. A second one would
                // skip the wipe.
                let only = Arc::get_mut(&mut run);
                debug_assert!(only.is_some(), "a sensitive chunk run is never shared");
                if let Some(run) = only {
                    run.wipe();
                }
            }
            start = end;
        }
        out
    }

    /// Lays out one paragraph, which starts at byte `base` of the text. Returns true when the line
    /// limit is reached.
    fn layout_para(&mut self, para: &Para, base: usize, next_start: usize) -> bool {
        let m = para.bounds.len() - 1;
        let mut s = 0;
        // An empty paragraph (m == 0) still makes one empty line.
        loop {
            let e = if m == 0 { 0 } else { self.line_end(para, s) };
            let last_allowed = self.max_lines == Some(self.out.lines.len() + 1);
            if last_allowed && (e < m || next_start < self.text.len()) {
                self.ellipsise(para, base, s, e);
                return true;
            }
            self.push_line(para, base, s, e, None);
            s = e;
            if s >= m {
                return false;
            }
        }
    }

    /// The end of the line that starts at boundary `s`: the last break opportunity whose trimmed
    /// width fits, else the last grapheme that fits, and at least one. Stops at the first boundary
    /// that is too wide, so the total work stays linear.
    fn line_end(&self, p: &Para, s: usize) -> usize {
        let m = p.bounds.len() - 1;
        let (mut best, mut fit) = (None, s + 1);
        for i in s + 1..=m {
            if p.xs[p.trimmed[i].max(s)] - p.xs[s] > self.limit {
                break;
            }
            fit = i;
            if p.can_break[i] {
                best = Some(i);
            }
        }
        best.unwrap_or(fit)
    }

    /// Replaces the end of the last allowed line with an ellipsis. When even that does not fit, the
    /// line is the ellipsis alone and wider than `max_width`.
    fn ellipsise(&mut self, p: &Para, base: usize, s: usize, e: usize) {
        self.out.truncated = true;
        let (fonts, shaper) = (&mut *self.fonts, &mut *self.shaper);
        let config = ShapeConfig::paragraph(self.px, self.shape.weight(), true);
        let ell = self
            .ellipsis
            .get_or_insert_with(|| shape_text(fonts, shaper, ELLIPSIS, config));
        let ell_w = ell.advance;
        let mut cut = p.trimmed[e].max(s);
        while cut > s && p.xs[cut] - p.xs[s] + ell_w > self.limit {
            cut -= 1;
        }
        // "word…" and not "word …".
        let cut = p.trimmed[cut].max(s);
        self.push_line(p, base, s, cut, Some(ell_w));
    }

    /// Appends the line `s..e` (boundary indices). With `ellipsis_w` the ellipsis follows the
    /// line's own glyphs.
    fn push_line(&mut self, p: &Para, base: usize, s: usize, e: usize, ellipsis_w: Option<f32>) {
        let x0 = p.xs[s];
        let lo = p.run.glyphs.partition_point(|g| g.cluster < p.bounds[s]);
        let hi = p.run.glyphs.partition_point(|g| g.cluster < p.bounds[e]);
        // Reserves room for the ellipsis too, because growing the list would free its first block
        // unwiped.
        let ellipsis_len = match (ellipsis_w, &self.ellipsis) {
            (Some(_), Some(ell)) => ell.glyphs.len(),
            _ => 0,
        };
        let mut glyphs = Vec::with_capacity(hi.max(lo) - lo + ellipsis_len);
        glyphs.extend(p.run.glyphs[lo..hi.max(lo)].iter().map(|g| ShapedGlyph {
            x: g.glyph.x - x0,
            ..g.glyph
        }));
        let mut width = p.xs[p.trimmed[e].max(s)] - x0;
        if let (Some(w), Some(ell)) = (ellipsis_w, &self.ellipsis) {
            let at = p.xs[e] - x0;
            glyphs.extend(ell.glyphs.iter().map(|g| ShapedGlyph {
                x: g.glyph.x + at,
                ..g.glyph
            }));
            width = at + w;
        }
        let baseline = self.out.lines.len() as f32 * self.metrics.line_px + self.metrics.baseline;
        self.out.lines.push(TextLine {
            range: base + p.bounds[s]..base + p.bounds[e],
            width: width.max(0.0),
            baseline,
            glyphs,
            carets: (s..=e)
                .map(|i| (base + p.bounds[i], p.xs[i] - x0))
                .collect(),
        });
    }
}

/// The grapheme boundaries usable as line ends. A boundary inside a ligature is dropped, because
/// splitting there would lose glyphs. Without clusters (no usable font) every boundary stays.
fn break_positions(graphemes: &[usize], clusters: &[usize]) -> Vec<usize> {
    graphemes
        .iter()
        .enumerate()
        .filter(|&(n, g)| n == 0 || clusters.is_empty() || clusters.binary_search(g).is_ok())
        .map(|(_, &g)| g)
        .collect()
}

/// Pen x of the cluster that starts at, or first follows, byte `offset`.
fn x_at(run: &Run, offset: usize) -> f32 {
    let i = run.glyphs.partition_point(|g| g.cluster < offset);
    run.glyphs.get(i).map_or(run.advance, |g| g.pen_x)
}

/// Where each paragraph ends: after each hard break and at the end of the text.
fn paragraph_ends(text: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    for (i, c) in text.char_indices() {
        match c {
            '\r' if text.as_bytes().get(i + 1) == Some(&b'\n') => {}
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                ends.push(i + c.len_utf8());
            }
            _ => {}
        }
    }
    if ends.last() != Some(&text.len()) {
        ends.push(text.len());
    }
    ends
}

/// The cache key of a chunk: its text with up to [`MAX_CONTEXT_CHARS`] characters on each side, and
/// the byte lengths of that context. At a forced cut the context can change the shaping (Arabic
/// joining), so a chunk is found again only beside the same text.
fn chunk_key(text: &str, start: usize, end: usize) -> (&str, (usize, usize)) {
    let from = text[..start]
        .char_indices()
        .rev()
        .take(MAX_CONTEXT_CHARS)
        .last()
        .map_or(start, |(i, _)| i);
    let after: usize = text[end..]
        .chars()
        .take(MAX_CONTEXT_CHARS)
        .map(char::len_utf8)
        .sum();
    (&text[from..end + after], (start - from, after))
}

/// Where the chunks of a long paragraph end, for chunks of about `max` bytes. `allowed` holds the
/// paragraph's break opportunities, in order.
///
/// # Exact cuts
///
/// Shaping the chunks in order, each after the [`Carry`] of the one before, must give the fonts,
/// glyph ids and positions of shaping the paragraph whole (positions up to `f32` rounding). A cut
/// at byte `b` is exact, and [`is_quiet_cut`] accepts it, when:
///
/// 1. **`b` is a grapheme boundary.**
/// 2. **The fonts and the script are settled at `b`**, so that no cluster before `b` depends on
///    text after it. The carry covers the other direction. For the fonts, the first grapheme before
///    `b` that is not a space or ASCII punctuation must start with a letter or a digit and not be
///    an emoji ([`text_before`]): neutral clusters then find their font inside the chunk. For the
///    script, a character with a strong script must lie before `b`, or none in the paragraph
///    ([`script_settled_from`]).
/// 3. **Nothing is shaped across `b`.** It follows a space, lies between two ideographs
///    ([`is_ideograph`]), or comes before a pictograph ([`is_pictograph`]), which starts a run of
///    the emoji font. The context that the shaper reads does not matter at such a cut.
///
/// This assumes that no emoji font draws letters or digits, that the primary font is not an emoji
/// font and has the space and ASCII punctuation, and that no font pairs a space with the next
/// glyph, an ideograph with its neighbour, or a pictograph with the text before it.
///
/// # Forced cuts
///
/// When `2 * max` bytes hold no exact cut (base64, or one long unbroken word), the chunk ends at a
/// boundary that keeps only rules 1 and 2. A ligature or a kerning pair across it is lost. Where
/// rule 2 holds nowhere, the chunk runs on to the first boundary where it does.
///
/// # Which cut
///
/// The first of these that exists, for a chunk from `start`:
/// 1. an exact cut `max / 2` to `max` bytes from `start`. Of several, the one with the lowest
///    [`cut_hash`]. The choice depends on the text around the cut and not on `start`, so after an
///    edit the chunks fall back into step and the rest of the paragraph comes from the cache;
/// 2. the last exact cut before that window;
/// 3. the first exact cut in the `max` bytes after it;
/// 4. the end of the paragraph, when it is within `2 * max` bytes;
/// 5. a forced cut ([`forced_end`]).
///
/// The cost is linear in the paragraph.
fn chunk_ends(text: &str, allowed: &[usize], max: usize) -> Vec<usize> {
    let settled = script_settled_from(text);
    let mut ends = Vec::new();
    let mut start = 0;
    while text.len() - start > max {
        let (lo, hi) = (start + max / 2, start + max);
        let from = allowed.partition_point(|&b| b < lo.max(start + 1));
        let to = allowed.partition_point(|&b| b <= hi);
        let best = allowed[from..to]
            .iter()
            .copied()
            .filter(|&b| is_quiet_cut(text, b, settled))
            .min_by_key(|&b| cut_hash(text, b));
        let end = best.unwrap_or_else(|| fallback_end(text, allowed, (start, max), settled));
        if end == text.len() {
            break;
        }
        ends.push(end);
        start = end;
    }
    ends.push(text.len());
    ends
}

/// Whether a cut at `b` is exact (see [`chunk_ends`]). `settled` is [`script_settled_from`] of
/// `text`.
fn is_quiet_cut(text: &str, b: usize, settled: usize) -> bool {
    #[cfg(test)]
    WORK.with(|w| w.set(w.get() + 1));
    let (Some(before), Some(after)) = (text[..b].chars().next_back(), text[b..].chars().next())
    else {
        return false;
    };
    // Rule 3, then 2, then 1: the cheapest first.
    (before == ' ' || (is_ideograph(before) && is_ideograph(after)) || is_pictograph(after))
        && b >= settled
        && text_before(text, b)
        && GraphemeCursor::new(b, text.len(), true).is_boundary(text, 0) == Ok(true)
}

/// Whether the fonts are settled at the grapheme boundary `b` (rule 2 of [`chunk_ends`]).
fn text_before(text: &str, b: usize) -> bool {
    plain_tail(text, b).is_some()
}

/// How a grapheme counts when looking back from a cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// Spaces and ASCII punctuation, which take the font of the text before them or the primary
    /// font.
    Plain,
    /// Starts with a letter or a digit and is not an emoji.
    Text,
    /// Emoji, symbols and other neutral characters, whose font may depend on text further on.
    Other,
}

fn class(g: &str) -> Class {
    if g.chars().all(|c| c == ' ' || c.is_ascii_punctuation()) {
        Class::Plain
    } else if g.chars().next().is_some_and(char::is_alphanumeric)
        && !is_neutral(g)
        && !is_emoji_cluster(g)
    {
        Class::Text
    } else {
        Class::Other
    }
}

/// How many plain graphemes lie between `b` and the text grapheme before it. `None` when another
/// kind comes first, or after [`MAX_NEUTRAL_WALK`] of them.
fn plain_tail(text: &str, b: usize) -> Option<usize> {
    // A pictograph ends an emoji cluster. Checking it here keeps the walk from counting every
    // regional indicator before a flag.
    if text[..b].chars().next_back().is_some_and(is_pictograph) {
        return None;
    }
    for (n, g) in text[..b]
        .graphemes(true)
        .rev()
        .take(MAX_NEUTRAL_WALK)
        .enumerate()
    {
        #[cfg(test)]
        WORK.with(|w| w.set(w.get() + g.len()));
        match class(g) {
            Class::Plain => {}
            Class::Text => return Some(n),
            Class::Other => return None,
        }
    }
    None
}

/// Keeps the look back from a cut, and so chunk finding, linear.
const MAX_NEUTRAL_WALK: usize = 64;

/// Han, kana and Hangul syllables, whose characters shape alone.
fn is_ideograph(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}'
        | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}')
}

/// A character that is an emoji by itself or only ever part of one, so no text font pairs it with a
/// letter.
fn is_pictograph(c: char) -> bool {
    is_emoji_cluster(c.encode_utf8(&mut [0; 4]))
}

/// FNV-1a of the 16 bytes before `b`.
fn cut_hash(text: &str, b: usize) -> u64 {
    text.as_bytes()[b.saturating_sub(16)..b]
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, &byte| {
            (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// Where a chunk from `start` ends when its window has no exact cut: choices 2 to 5 of
/// [`chunk_ends`].
fn fallback_end(
    text: &str,
    allowed: &[usize],
    (start, max): (usize, usize),
    settled: usize,
) -> usize {
    let (lo, hi) = (start + max / 2, start + max);
    let far = hi.saturating_add(max);
    let after = |b: usize| allowed.partition_point(|&a| a <= b);
    let (first, window) = (after(start), allowed.partition_point(|&a| a < lo));
    let exact = |b: &usize| is_quiet_cut(text, *b, settled);
    let short = allowed[first..window.max(first)]
        .iter()
        .rev()
        .copied()
        .find(exact);
    let long = || allowed[after(hi)..after(far)].iter().copied().find(exact);
    match short.or_else(long) {
        Some(b) => b,
        None if text.len() <= far => text.len(),
        None => forced_end(text, allowed, (start, max), settled),
    }
}

/// A forced cut for a chunk from `start`: the last boundary within `max` bytes where the fonts and
/// the script are settled.
///
/// With none there, the chunk runs on to the first such boundary. If the `max` bytes after it hold
/// an exact cut or the paragraph's end, the chunk ends there instead.
fn forced_end(
    text: &str,
    allowed: &[usize],
    (start, max): (usize, usize),
    settled: usize,
) -> usize {
    let hi = start + max;
    let mut tail = plain_tail(text, start);
    let mut last = None;
    for (i, g) in text[start..].grapheme_indices(true) {
        #[cfg(test)]
        WORK.with(|w| w.set(w.get() + g.len()));
        let end = start + i + g.len();
        if let Some(b) = last
            && end > hi
        {
            return b;
        }
        tail = match class(g) {
            Class::Plain => tail.map(|n| n + 1).filter(|&n| n < MAX_NEUTRAL_WALK),
            Class::Text => Some(0),
            Class::Other => None,
        };
        if tail.is_none() || end < settled || end == text.len() {
            continue;
        }
        if end <= hi {
            last = Some(end);
            continue;
        }
        let from = allowed.partition_point(|&b| b < end);
        let to = allowed.partition_point(|&b| b <= end.saturating_add(max));
        return match allowed[from..to]
            .iter()
            .find(|&&b| is_quiet_cut(text, b, settled))
        {
            Some(&b) => b,
            None if text.len() - end <= max => text.len(),
            None => end,
        };
    }
    text.len()
}

#[cfg(test)]
thread_local! {
    static WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static WIPES: std::cell::Cell<[usize; WIPED_KINDS]> =
        const { std::cell::Cell::new([0; WIPED_KINDS]) };
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) enum Wiped {
    /// A [`TextLayout`]. Its lists count as [`Wiped::List`] too.
    Layout,
    /// A [`Para`]. Its run and lists count too.
    Para,
    /// A [`Run`]. Its glyph list counts too.
    Run,
    /// One list. Must stay the last kind, because [`WIPED_KINDS`] counts from it.
    List,
}

#[cfg(test)]
const WIPED_KINDS: usize = Wiped::List as usize + 1;

/// `try_with`, because a layout may drop while the thread's locals are torn down.
#[cfg(test)]
pub(crate) fn count_wipe(what: Wiped) {
    let _ = WIPES.try_with(|w| {
        let mut n = w.get();
        n[what as usize] += 1;
        w.set(n);
    });
}

#[cfg(test)]
fn wipes() -> [usize; WIPED_KINDS] {
    WIPES.with(std::cell::Cell::get)
}

/// Byte length of the hard break that ends `paragraph`.
fn terminator_len(paragraph: &str) -> usize {
    if paragraph.ends_with("\r\n") {
        return 2;
    }
    match paragraph.chars().next_back() {
        Some(c @ ('\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}')) => {
            c.len_utf8()
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
