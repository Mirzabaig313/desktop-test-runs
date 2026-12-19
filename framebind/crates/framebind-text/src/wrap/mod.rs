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

/// Text style for [`crate::TextPainter::layout`].
///
/// Other crates build one with [`TextStyle::new`] or [`TextStyle::default`] and the `with_`
/// methods, and read or set its fields; it is `#[non_exhaustive]`, so a field added later (italic,
/// letter spacing, a font family) takes its default and breaks no caller. A field that changes
/// how text is shaped (not just how lines are placed) must join `ShapeKey`, the paragraph
/// cache's key, in `ShapeKey::of`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextStyle {
    /// The font size, in the caller's units: physical px when calling
    /// [`crate::TextPainter::layout`] directly. A UI layer that works in logical units scales it
    /// first (`framebind-core` gives a size in dp and lays out at dp × scale × font scale). A size
    /// over 8,192 is laid out at 8,192; one that is not finite or not positive lays out
    /// nothing (a layout with no lines).
    pub px: f32,
    /// Line height as a multiple of `px`, e.g. 1.3; held to 0.5..=10, and NaN or negative
    /// counts as 1.
    pub line_height: f32,
    /// Cut the text after this many lines with an ellipsis; `None` for no limit.
    pub max_lines: Option<u32>,
    /// Lay the text out for editing: a trailing hard break adds an empty last line (so a caret
    /// after `"abc\n"` has a line to sit on), and `max_lines` and the ellipsis are ignored (an
    /// editor never hides text the user is typing).
    pub editable: bool,
    /// The text is a secret: a revealed password, a vault value, an OTP or recovery code. The
    /// painter keeps nothing of it after the layout (no paragraph cache entry) and sends none of it
    /// to the font reading thread; it costs a reshape of every paragraph each time. When the layout
    /// begins, the paragraphs and chunks a plain layout of the same text cached (at any size or
    /// weight, before the text turned secret) are evicted and wiped: one hash lookup per paragraph
    /// and chunk. A style that stops being sensitive makes later layouts plain and cacheable again.
    /// The [`TextLayout`] wipes itself when it drops, and the painter's own working copies (each
    /// paragraph's glyphs, clusters, grapheme boundaries, break opportunities and positions, and
    /// each chunk's run) are wiped before the layout returns, and so is the shaper's buffer: a
    /// sensitive layout shapes in one of its own, which is zeroed over the items it showed before
    /// each run and when the layout returns. These copies are not reached and rely on the app's
    /// global allocator zeroing what it frees: what harfrust keeps that its API does not expose
    /// (a digest and a glyph set, and a run that outgrows the room the buffer was given up front,
    /// twice the text and 8 items); each font's run before a paragraph's runs
    /// are joined, and the itemiser's run ranges; the byte offsets where the paragraphs and the
    /// chunks of a long paragraph end; the old blocks a list leaves when it grows while the layout
    /// is built (for example the line list, a paragraph's boundary lists, a joined run); on a panic
    /// mid-layout, the working lists and runs of the paragraph being measured; and layouts made
    /// before the text was marked sensitive, which their owner drops (`framebind-core` drops an
    /// element's at once when its text turns secret). A wiped list keeps its capacity, so the size
    /// of each freed block still shows the text's length in glyphs and caret stops, and its line
    /// count. Decrypted note bodies stay cacheable and are wiped by
    /// [`crate::TextPainter::clear_text_caches`], which the host calls under memory pressure and,
    /// once the app has them, on lock and sign-out.
    pub sensitive: bool,
    /// The font weight, as CSS and OpenType number it: 400 regular, 700 bold
    /// ([`crate::weight`]), held to 1..=1000. A face with a `wght` axis is set to it, which
    /// changes its advances and outlines; a face without one keeps its advances and is drawn
    /// emboldened from 600 when it is two grades (200) or more lighter, as Android does. Color
    /// glyphs never change. A UI layer adds the user's weight adjustment first (`framebind-core` adds
    /// the one the system's bold-text setting asks for).
    pub weight: u16,
}

impl TextStyle {
    /// The [default](TextStyle::default) style at `px`.
    #[must_use]
    pub fn new(px: f32) -> Self {
        TextStyle {
            px,
            ..TextStyle::default()
        }
    }

    /// With [`TextStyle::px`] set.
    #[must_use]
    pub fn with_px(self, px: f32) -> Self {
        TextStyle { px, ..self }
    }

    /// With [`TextStyle::line_height`] set.
    #[must_use]
    pub fn with_line_height(self, line_height: f32) -> Self {
        TextStyle {
            line_height,
            ..self
        }
    }

    /// With [`TextStyle::max_lines`] set.
    #[must_use]
    pub fn with_max_lines(self, max_lines: Option<u32>) -> Self {
        TextStyle { max_lines, ..self }
    }

    /// With [`TextStyle::editable`] set.
    #[must_use]
    pub fn with_editable(self, editable: bool) -> Self {
        TextStyle { editable, ..self }
    }

    /// With [`TextStyle::sensitive`] set.
    #[must_use]
    pub fn with_sensitive(self, sensitive: bool) -> Self {
        TextStyle { sensitive, ..self }
    }

    /// With [`TextStyle::weight`] set.
    #[must_use]
    pub fn with_weight(self, weight: u16) -> Self {
        TextStyle { weight, ..self }
    }
}

impl Default for TextStyle {
    /// 16 px, line height 1.3, no line limit.
    fn default() -> Self {
        TextStyle {
            px: 16.0,
            line_height: 1.3,
            max_lines: None,
            editable: false,
            sensitive: false,
            weight: crate::weight::REGULAR,
        }
    }
}

/// One laid-out line.
///
/// Its `Debug` prints no field (`TextLine { .. }`): its glyphs, range and caret stops map back to
/// the text, and a line cannot know whether that text was a secret.
#[derive(Clone, PartialEq)]
pub struct TextLine {
    /// Byte range in the source text, without the hard-break character. When
    /// the line ends in an ellipsis, the ellipsis is not part of the range.
    pub range: Range<usize>,
    /// Width without trailing spaces.
    pub width: f32,
    /// Distance from the top of the layout to this line's baseline.
    pub baseline: f32,
    /// Glyphs with x relative to the line start and y relative to the baseline.
    pub glyphs: Vec<ShapedGlyph>,
    /// Caret stops: a byte offset and its x relative to the line start, one for every grapheme
    /// boundary from `range.start` to `range.end` inclusive. A boundary inside a ligature
    /// cluster has no stop. On a soft-wrapped line the last stop has the same offset as the
    /// next line's first.
    pub carets: Vec<(usize, f32)>,
}

/// Measured, wrapped text, in the pixels of the style's `px`. A style whose `px` is not finite
/// and positive gives a layout with no lines and all sizes 0.
///
/// A layout of [`TextStyle::sensitive`] text wipes itself when it drops: each line's byte
/// range, width and baseline, its glyphs (ids, positions and font indices) and its caret stops
/// are overwritten, each list up to its capacity, and so are the layout's width and height. A
/// plain layout's drop only reads that flag. A clone is a copy that wipes itself; a layout
/// shared through `Rc` is wiped once, when the last `Rc` goes. A field a caller clones, takes or
/// truncates out of a layout before it drops is the caller's to wipe.
///
/// Because of that `Drop`, a field cannot be moved out of a layout (`let lines = layout.lines;`
/// does not compile): clone it, or take it with `std::mem::take` through a `&mut`. Two layouts
/// are equal only when both or neither are sensitive.
///
/// Its `Debug` never prints a glyph, a byte range, a position or a caret stop. A plain layout
/// prints counts and sizes: its lines, glyphs and caret stops counted, its width, height,
/// truncation, line height, size and weight. A sensitive layout prints only that it is
/// sensitive and its style (line height, size and weight), since its counts and its width
/// measure the secret. [`TextLine`], [`ShapedGlyph`] and [`CaretBox`] cannot know whether their
/// text was a secret, so their `Debug` prints no field.
#[derive(Clone, PartialEq)]
pub struct TextLayout {
    /// The lines, top to bottom; an empty text is one empty line.
    pub lines: Vec<TextLine>,
    /// The widest line's width, trailing spaces left out (an ellipsis counted).
    pub width: f32,
    /// The number of lines × [`TextLayout::line_px`].
    pub height: f32,
    /// The text was cut at [`TextStyle::max_lines`] and ends in an ellipsis.
    pub truncated: bool,
    /// Height of one line box, in the same px as the glyphs.
    pub line_px: f32,
    /// Pixel size the glyphs were shaped at, needed to rasterise them.
    pub(crate) px: f32,
    /// Weight the glyphs were shaped at, needed to rasterise them.
    pub(crate) weight: u16,
    /// Laid out from [`TextStyle::sensitive`] text: wiped when it drops.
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
    /// Counts and sizes of a plain layout; only the style of a sensitive one (see the type's
    /// docs), so no glyph or measure of a secret reaches a log or a panic message.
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

/// A caret's box in layout px: x, the line's top, its bottom, and the line index. Returned by
/// [`TextLayout::caret`].
///
/// Its `Debug` prints no field (`CaretBox { .. }`): the caret's x measures the text before it.
#[derive(Clone, Copy, PartialEq)]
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
    /// Pixel size the glyphs were shaped at (after clamping the style's `px`).
    pub fn px(&self) -> f32 {
        self.px
    }

    /// Weight the glyphs were shaped at (after holding the style's `weight` to 1..=1000).
    pub fn weight(&self) -> u16 {
        self.weight
    }

    /// Byte range of `line` (clamped to the last line); empty for a layout without lines.
    pub fn line_range(&self, line: usize) -> Range<usize> {
        self.lines
            .get(line.min(self.lines.len().saturating_sub(1)))
            .map_or(0..0, |l| l.range.clone())
    }

    /// Where the caret at `byte` is drawn. A byte between stops rounds down to the stop before
    /// it. A byte at a soft wrap belongs to the start of the next line (downstream affinity),
    /// and a byte past the end acts as the end, which belongs to the last line.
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

    /// The byte offset nearest to the point (`x`, `y`) in layout px. `y` picks the line, clamped
    /// to the first and last; `x` picks the nearest stop on it, and an `x` past either end of
    /// the line (infinite included) its first or last stop. On a soft-wrapped line the stop
    /// shared with the next line is left out, so a tap past the end of a line never lands on
    /// the next line.
    pub fn offset_at(&self, x: f32, y: f32) -> usize {
        if self.lines.is_empty() {
            return 0;
        }
        let row = self.row_at(y);
        let line = &self.lines[row];
        // The last stop of a soft-wrapped line is also the next line's first: skip it so the
        // caret stays on this line (before the trailing space, as Android does).
        let soft = self
            .lines
            .get(row + 1)
            .is_some_and(|n| n.range.start == line.range.end);
        let keep = line.carets.len() - usize::from(soft && line.carets.len() > 1);
        let stops = &line.carets[..keep];
        // Clamped to the stops, an infinite x is not equally far (infinitely) from all of them.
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

    /// The line under `y`: by line boxes, or, in a layout without a usable line height, the
    /// line whose baseline is nearest. NaN picks the first line.
    fn row_at(&self, y: f32) -> usize {
        let last = self.lines.len() - 1;
        if self.line_px > 0.0 && self.line_px.is_finite() {
            // `as usize` saturates and maps NaN and negatives to 0.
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

    /// Selection boxes for `range` as `[x, y, w, h]`, one per line it touches, as tall as the
    /// line box. A line whose hard break is inside the range gets an extra quarter em of width,
    /// so an empty selected line still shows.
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

    /// Overwrites what maps back to the text (see the type's docs). Allocates nothing.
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
        // Layout only pushes lines, so the room past the end of `lines` never held one.
        zeroize::optimization_barrier(self.lines.as_slice());
        zeroize::optimization_barrier(&*self);
        #[cfg(test)]
        count_wipe(Wiped::Layout);
    }
}

/// Overwrites `v` with `zero` up to its capacity and leaves it that long, so no element it held
/// and no slot of its room past the end keeps a value. Allocates nothing: the length never
/// passes the capacity. The list's capacity, and so the size of the block it frees, is left as
/// it was.
///
/// Every list of shaped or laid-out text is wiped here, not with `zeroize`'s own wipe for
/// `Vec`: one function counts every list for the tests, and it leaves the list at its full
/// capacity, so a test reads that the room past the old length is zero too.
pub(crate) fn wipe_vec<T: Copy>(v: &mut Vec<T>, zero: T) {
    // A list of a zero-sized type has a capacity of `usize::MAX`: refused when compiled.
    const { assert!(size_of::<T>() > 0, "wipe_vec of a zero-sized type") };
    v.clear();
    v.resize(v.capacity(), zero);
    // Keeps the writes from being removed as dead stores before the free that follows.
    zeroize::optimization_barrier(v.as_slice());
    #[cfg(test)]
    count_list_wipe(size_of_val(v.as_slice()));
}

/// The least room, in items, [`reserve_wiped`] gives a list: lists of glyph shapes start big
/// enough that most outlines never grow them.
const MIN_WIPED_ROOM: usize = 64;

/// Makes room in `v` for `more` more items. A list that is full moves to a block of its own and
/// the old block is wiped ([`wipe_vec`]) before it is freed, so growing leaves no block of glyph
/// shapes, which tell what text was drawn, to the allocator. `Vec`'s own growth would free the
/// old block as it is. The new room is at least double the old and [`MIN_WIPED_ROOM`] items.
pub(crate) fn reserve_wiped<T: Copy>(v: &mut Vec<T>, more: usize, zero: T) {
    if v.capacity() - v.len() >= more {
        return;
    }
    let doubled = v.capacity().saturating_mul(2);
    let room = v
        .len()
        .saturating_add(more)
        .max(doubled)
        .max(MIN_WIPED_ROOM);
    let mut bigger = Vec::with_capacity(room);
    bigger.extend_from_slice(v);
    if v.capacity() > 0 {
        wipe_vec(v, zero);
    }
    *v = bigger;
}

/// x of the last caret stop at or before `byte` on `line` (the first stop when there is none).
fn stop_x(line: &TextLine, byte: usize) -> f32 {
    let i = line.carets.partition_point(|&(b, _)| b <= byte);
    line.carets
        .get(i.saturating_sub(1))
        .map_or(0.0, |&(_, x)| x)
}

const MAX_PX: f32 = 8192.0;
const MAX_LINE_HEIGHT: f32 = 10.0;
/// Below half an em, lines overlap too much to read; at 0 they would all sit on one baseline
/// and a tap could only ever reach the first.
const MIN_LINE_HEIGHT: f32 = 0.5;
const ELLIPSIS: &str = "\u{2026}";

/// What shaping depends on besides the text, built from a [`TextStyle`] here and only here,
/// so a style field that changes shaping cannot be left out of the cache key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ShapeKey {
    /// The pixel size shaped at, clamped as layout clamps it, as bits.
    px: u32,
    /// The weight shaped at, held to 1..=1000: a variable face's advances follow it.
    weight: u16,
}

impl ShapeKey {
    /// `None` for a style that lays out nothing (a size that is not finite and positive).
    fn of(style: &TextStyle) -> Option<ShapeKey> {
        (style.px.is_finite() && style.px > 0.0).then(|| ShapeKey {
            px: style.px.min(MAX_PX).to_bits(),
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

/// Lays `text` out in lines of at most `max_width` pixels.
///
/// Method: break the text into paragraphs at UAX #14 mandatory breaks, shape
/// each paragraph once (one shaping run per font, see [`shape_text`]), and turn the shaped clusters into an x position for
/// every grapheme boundary. Shaped paragraphs are kept in `cache` (see [`ParaCache`]), so
/// laying out a long note again after an edit shapes only the paragraph that changed; a
/// paragraph over [`CHUNK_BYTES`] is shaped in chunks (see [`chunk_ends`]), so an edit in
/// one long line shapes one chunk. `frame` is the caller's frame count: the cache spares
/// whatever was used in the current frame. Lines are then chosen greedily over those
/// positions, so no break candidate causes a reshape. Lines keep slices of the
/// paragraph's glyphs; only the ellipsis is shaped separately. This skips
/// kerning or ligature changes across a line end, which can only matter at a
/// break in the middle of a word, and there the shaped glyphs are still the
/// right ones for the characters on that line.
///
/// A [`TextStyle::sensitive`] text is neither looked up in the cache nor kept there, and
/// none of it is sent to the font reading thread; the entries a plain layout of the same text
/// left are evicted, wiped, as each of its paragraphs and chunks is shaped.
///
/// Left to right only: right-to-left text is shaped but laid out left to
/// right (there is no bidi reordering). A trailing hard break does not add an empty line,
/// an empty text is one empty line, and `max_lines` below 1 counts as 1.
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
    // Line metrics come from the primary font, so lines keep one height whatever falls back.
    // Reading them is a call into its model, which a panic retires as shaping's does.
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
    // A sensitive text shapes in a buffer of its own, dropped with this call, so the painter's
    // kept buffer never holds its glyphs.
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

/// The most grapheme boundaries and glyphs [`ParaCache`] keeps from frames before the current
/// one: about 55 bytes each, so some 14 MB. What the current frame used is kept up to twice
/// that, and what the latest layout used always, however long the text.
const MAX_CACHED_BOUNDS: usize = 256 * 1024;

/// A paragraph longer than this many bytes is shaped in chunks of about that size (half to
/// all of it, wherever the text has a cut there: see [`chunk_ends`]).
const CHUNK_BYTES: usize = 4096;

/// What a cache entry holds: a laid-out paragraph (keyed by its text with its hard break), or
/// the shaped run of one chunk of a long paragraph (keyed by the chunk's text with the context
/// the shaper reads on each side of it, see [`chunk_key`], the bytes of that context, whether
/// it is the paragraph's last, and the fonts and script the text before it left, which its
/// fonts and scripts depend on).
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
    /// The part of the kind the cache's hash key holds: the variant and whether a chunk ends
    /// its paragraph, not the carry. With the size and weight also left out of the key, every
    /// entry of one text and variant lands in one bucket, so [`ParaCache::evict`] finds them by
    /// the text alone.
    fn bucket(self) -> (bool, bool) {
        match self {
            Kind::Paragraph => (false, false),
            Kind::Chunk { ends_paragraph, .. } => (true, ends_paragraph),
        }
    }
}

enum Shaped {
    Para(Arc<Para>),
    /// A chunk's run and the fonts it leaves for the next chunk.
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

/// Shaped paragraphs and chunks kept between layouts, by their text, [`ShapeKey`] and
/// [`Kind`]. Line breaking reads only a paragraph's boundaries, widths and break
/// opportunities, so a cached paragraph serves any width; a change of fonts (see
/// [`FontCollection::poll`]) clears it.
///
/// It holds the text of what was laid out, so it is never given sensitive text (see
/// [`TextStyle::sensitive`]), drops the entries of a text when a sensitive layout of that text
/// begins ([`ParaCache::evict`]), wipes its copies of the text and the paragraphs and runs it
/// drops, and is wiped whole by [`crate::TextPainter::clear_text_caches`].
pub(crate) struct ParaCache {
    /// By a hash of the key; a bucket holds the entries whose hashes collide.
    entries: HashMap<u64, Vec<Cached>>,
    /// The current frame; an entry's `used` is the frame that last used it.
    tick: u64,
    /// Counts layouts; an entry's `used_seq` is the layout that last used it.
    seq: u64,
    /// Boundaries and glyphs held in all.
    size: usize,
    /// Paragraphs longer than this are shaped in chunks ([`CHUNK_BYTES`]; tests change it).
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
    /// Wipes the copy of the text, and the paragraph or run (its glyphs, and a paragraph's
    /// boundaries, positions and breaks, which all map back to it) when no layout is still
    /// using it. Every drop wipes, an ordinary eviction of plain text too: one pass over what
    /// is freed, as the run's wipe already was.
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
        // A `Paragraph` kind keeps the stale bytes of the chunk it shares its room with, which
        // were once a text's own (the fonts and script its text before left). A defined chunk
        // is written first and its carry wiped, so no payload byte is left in the entry.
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
    /// How many shaped paragraphs and runs are kept.
    pub(crate) fn len(&self) -> usize {
        self.entries.values().map(Vec::len).sum()
    }

    /// Drops (and so wipes) everything.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.size = 0;
    }

    /// [`ParaCache::clear`], and the table itself is freed: a cleared table keeps the hash of
    /// every text it held, which tells a short text apart. The next layout grows a new one.
    pub(crate) fn forget(&mut self) {
        drop(std::mem::take(&mut self.entries));
        self.size = 0;
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.size == 0
    }

    /// The room of the table of paragraph hashes, for tests that a wipe frees it.
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.entries.capacity()
    }

    #[cfg(test)]
    pub(crate) fn set_chunk_bytes(&mut self, bytes: usize) {
        self.chunk_bytes = bytes;
    }

    /// The bucket of `text` laid out as `kind` (see [`Kind::bucket`]): its entries at every
    /// size, weight and carry share it, and [`ParaCache::find`] tells them apart.
    fn key(text: &str, kind: Kind) -> u64 {
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        kind.bucket().hash(&mut h);
        h.finish()
    }

    /// Drops, and so wipes, every entry of `text` laid out as `kind`'s variant, at any size,
    /// weight or carry: the entries a plain layout of the same text made. One hash lookup and
    /// a pass over that one bucket (the text's sizes, weights and carries, and any text whose
    /// hash collides), never over the cache.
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

    /// Over [`MAX_CACHED_BOUNDS`], drops the least recently used entries down to three
    /// quarters of it, sparing those of the current frame while they come to at most twice
    /// the bound; past that (many long texts laid out with no frame between them), only the
    /// latest layout's are kept.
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
        self.entries.retain(|_, bucket| {
            retain_wiping(bucket, |c| c.used >= cutoff);
            !bucket.is_empty()
        });
        self.size = self
            .entries
            .values()
            .flatten()
            .map(|c| c.value.size())
            .sum();
        if self.size > 2 * MAX_CACHED_BOUNDS {
            let seq = self.seq;
            self.entries.retain(|_, bucket| {
                retain_wiping(bucket, |c| c.used_seq == seq);
                !bucket.is_empty()
            });
            self.size = self
                .entries
                .values()
                .flatten()
                .map(|c| c.value.size())
                .sum();
        }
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

/// The font's ascender, descender and units per em at its default location, by ttf-parser
/// 0.25.1's rule (`Face::ascender`, `Face::descender`), which line layout followed before the
/// font model, so line heights do not move:
/// - with `USE_TYPO_METRICS` set in an `OS/2` of version 4 or later, the `OS/2` typographic
///   values;
/// - else `hhea`'s; where `hhea`'s value is 0, the `OS/2` typographic value, and where that is
///   0 too, the Windows value (`usWinAscent`, and `usWinDescent` negated as an `i16`, as
///   ttf-parser reads it).
///
/// ttf-parser added `MVAR`'s delta for each value; at the default location every delta is 0.
/// An `OS/2` table shorter than its version's fields, or of a version past 5, counts as
/// absent, as ttf-parser read none. `None` when `hhea` cannot be read or the units per em are
/// unusable (see [`crate::font::units_per_em`]), as ttf-parser parsed no face without them.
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

/// One paragraph, shaped once. `bounds` are the grapheme boundaries (byte offsets
/// from the paragraph start: the first is 0, the last its length) and the other
/// vectors are indexed the same way. Nothing in it depends on where the paragraph
/// sits in the text, so [`ParaCache`] can hand it to any layout.
pub(crate) struct Para {
    run: Run,
    bounds: Vec<usize>,
    /// Pen x at each boundary.
    xs: Vec<f32>,
    /// Boundary index after dropping trailing white space.
    trimmed: Vec<usize>,
    /// UAX #14 break opportunity at this boundary (the paragraph end always is).
    can_break: Vec<bool>,
    /// Laid out from [`TextStyle::sensitive`] text: never cached, and wiped when it drops.
    sensitive: bool,
}

impl Para {
    /// The paragraph `slice`, shaped as `run`, whose break opportunities are `allowed`. With
    /// `sensitive`, the working lists that hold the text's boundaries are wiped before they go,
    /// and the paragraph wipes itself when it drops.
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

    /// Overwrites the glyphs, clusters, positions and boundaries, which map back to the text.
    /// Allocates nothing.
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
    /// The layout being built, flagged sensitive from the start: lines go straight into it, so
    /// a panic mid-layout drops them with its wipe.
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

    /// The paragraph `start..end`, whose hard break ends at `next`: from the cache, else
    /// shaped and kept there.
    fn para(&mut self, start: usize, end: usize, next: usize) -> Arc<Para> {
        // The hard break is part of the key: break opportunities are found with it in place.
        let whole = &self.text[start..next];
        if self.sensitive {
            // A plain layout of the same text, made before it turned secret, left its paragraph
            // here: it goes now, wiped.
            self.cache.evict(whole, Kind::Paragraph);
        } else if let Some(para) = self.cache.para(whole, self.shape) {
            return para;
        }
        let slice = &self.text[start..end];
        // UAX #14 starts afresh after a mandatory break, so a paragraph's opportunities need
        // only its own text.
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

    /// Shapes `text` (one paragraph, or a chunk after `carry` with the paragraph's text
    /// `around` it) with the fallback fonts. `(starts, ends)` say whether the text starts and
    /// ends its paragraph.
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

    /// Shapes a long paragraph `slice` chunk by chunk (see [`chunk_ends`]), each chunk from
    /// the cache when it is there, and joins the runs: clusters and x positions move by the
    /// chunk's offset and the advance before it. Each chunk is itemised after the fonts and
    /// the script the one before it left, so it picks the fonts and scripts shaping the
    /// paragraph whole would, and is shaped with the paragraph's text around it as context.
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
                // As for a paragraph: a plain layout's chunk of the same text goes, wiped.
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
                    // Only the first chunk starts the paragraph. The cache key needs no such
                    // flag: a later chunk starts at a cluster boundary after other text, never
                    // with the combining mark that the flag gives a dotted circle.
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
                // A sensitive chunk is never cached, so this is its only handle. A second
                // owner would skip the wipe: a debug build stops there.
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

    /// Lays one paragraph out, which starts at byte `base` of the text. `next_start` is
    /// where the following paragraph begins. Returns true when layout is finished (line
    /// budget reached).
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

    /// Greedy end of the line that starts at boundary `s`: the last break
    /// opportunity whose trimmed width fits, else the last grapheme that fits
    /// (at least one, so layout always advances). The scan stops at the first
    /// boundary that is too wide, so total work stays linear.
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

    /// Replaces the end of the last allowed line `s..e` with an ellipsis.
    /// When even "…" does not fit, the line is the ellipsis alone and is
    /// wider than `max_width`.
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
        // "word …" reads better as "word…".
        let cut = p.trimmed[cut].max(s);
        self.push_line(p, base, s, cut, Some(ell_w));
    }

    /// Appends the line `s..e` (boundary indices) of the paragraph at byte `base`. With
    /// `ellipsis_w` set the ellipsis glyphs follow the line's own glyphs.
    fn push_line(&mut self, p: &Para, base: usize, s: usize, e: usize, ellipsis_w: Option<f32>) {
        let x0 = p.xs[s];
        let lo = p.run.glyphs.partition_point(|g| g.cluster < p.bounds[s]);
        let hi = p.run.glyphs.partition_point(|g| g.cluster < p.bounds[e]);
        // Room for the ellipsis too, from the start: growing the list would free its first
        // block, with the line's glyphs in it, unwiped.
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

/// Grapheme boundaries (offsets relative to the paragraph) usable as line
/// ends. A boundary inside a multi-grapheme shaping cluster (a ligature) is
/// dropped: splitting there would leave the glyph on one line and its other
/// characters on the next, so text would lose glyphs. The first boundary is
/// always kept. Without clusters (no usable font) every boundary stays.
fn break_positions(graphemes: &[usize], clusters: &[usize]) -> Vec<usize> {
    graphemes
        .iter()
        .enumerate()
        .filter(|&(n, g)| n == 0 || clusters.is_empty() || clusters.binary_search(g).is_ok())
        .map(|(_, &g)| g)
        .collect()
}

/// Pen x of the cluster that starts at (or first follows) byte `offset` of the run.
fn x_at(run: &Run, offset: usize) -> f32 {
    let i = run.glyphs.partition_point(|g| g.cluster < offset);
    run.glyphs.get(i).map_or(run.advance, |g| g.pen_x)
}

/// Where each paragraph ends: after each hard break (UAX #14's mandatory breaks: LF, CR,
/// CR LF, NEL, VT, FF, LS and PS), and at the end of the text.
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

/// The cache key of the chunk `start..end` of the paragraph `text`: the chunk with up to
/// [`MAX_CONTEXT_CHARS`] characters on each side, the context it is shaped with, and the bytes
/// of that context before and after the chunk. At an exact cut the context changes nothing
/// the shaper draws (a space, an ideograph or a pictograph sits at the cut), but at a forced
/// cut it can (Arabic joining), so a chunk is found again only beside the same text.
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

/// Where the chunks of a long paragraph `text` end (byte offsets into it, the last its
/// length), for chunks of about `max` bytes. `allowed` holds the paragraph's break
/// opportunities, in order.
///
/// # The invariant
///
/// Shaping the chunks in order, each after the [`Carry`] of the one before, gives what
/// shaping the paragraph whole gives: the same font for every cluster, the same glyph ids
/// and the same x positions (to within the rounding of the sums that place them), and so the
/// same `break_positions` and caret stops. (The sums differ in their last bits, so a line
/// that fills its width to within that rounding may wrap one cluster sooner or later.) A cut
/// at byte `b` keeps that when three things hold. A cut where they do is called exact, and
/// [`is_quiet_cut`] tests for it.
///
/// 1. **`b` is a grapheme boundary.** Both ways then see the same clusters.
/// 2. **The fonts and the script are settled at `b`** ([`text_before`], and `b` at or after
///    [`script_settled_from`]). The itemiser ([`FontCollection::itemise_after`]) picks a
///    cluster's font and script from what comes before it and from what comes after it.
///    - What comes before is `last_text`, `prev_text` and `prev`, and the last strong script,
///      and the carry hands all four on. So the chunk after `b` always gets the fonts and the
///      scripts it gets whole.
///    - What comes after is `next_text`, the font of the next text cluster, which a neutral
///      cluster asks for when its `near` is an emoji font; `first`, the first font picked,
///      which the neutral clusters that open a paragraph ask for; and the first strong script,
///      which the Common clusters that open a paragraph take. A chunk cannot see past its own
///      end, so the chunk before `b` must hold no cluster whose answer lies after `b`.
///
///    For the fonts that is so when, looking back from `b` over plain clusters (spaces and
///    ASCII punctuation), the first other cluster is a text cluster: one that starts with a
///    letter or a digit and is not an emoji. The plain clusters after it take its font, or the
///    primary font when its font lacks them, and ask for nothing. Every neutral cluster
///    before it finds its `next_text` and its `first` at that text cluster or sooner, inside
///    the chunk. For the script it is so when a character with a strong script lies before
///    `b`, or none lies in the paragraph: Common text after a strong letter looks back, not
///    ahead. A digit is a text cluster with no strong script, so a paragraph that opens with
///    digits and spaces has no exact cut before its first letter.
/// 3. **Nothing is shaped across `b`.** The clusters on the two sides are in different runs
///    (of one font and one script), which are shaped apart in the whole paragraph too, or in
///    one run that the shaper does not join at `b`. One of these makes it so:
///    - `b` follows a space: no ligature, kerning pair or mark reaches across one;
///    - `b` lies between two ideographs ([`is_ideograph`]): each shapes alone;
///    - `b` comes before a pictograph ([`is_pictograph`]): with 2, text ends a text font's
///      run there and the emoji font's run begins.
///
///    Each run is shaped with up to [`MAX_CONTEXT_CHARS`] characters of the paragraph on each
///    side as context, and a chunk's runs too (the text across the cut). harfrust reads
///    context only for Arabic joining, an Indic left matra at a word start and the dotted
///    circle, and the character at an exact cut decides each: a space joins nothing and
///    starts a word, ideographs are not shaped by those shapers, a pictograph joins nothing,
///    and the dotted circle needs the start of the paragraph. So at an exact cut a chunk's run
///    is the one it is whole whatever text lies around it, and at a forced cut the context can
///    change it, which is why the cache keys a chunk with its context ([`chunk_key`]).
///
/// What these rules assume of the fonts, and nothing else:
/// - a cluster that starts with a letter or a digit is never drawn from an emoji font, and
///   the primary font is not one and has the space and ASCII punctuation (for 2);
/// - no font pairs a space with the glyph after it, an ideograph with its neighbour, or a
///   pictograph with the text before it (for 3).
///
/// Each run is shaped with the script the itemiser gives it, which the carry hands across a
/// cut, so a chunk's part of a run is shaped with the script the whole run has: nothing is
/// assumed of the shaper's own guess of a script.
///
/// # The one exception: forced cuts
///
/// When the `2 * max` bytes from a chunk's start hold no exact cut and the paragraph goes on
/// past them (base64, or one unbroken word longer than that), the chunk ends at a forced cut:
/// a boundary that keeps 1 and 2 but not 3. Every cluster still gets the font it gets whole.
/// The two clusters at the cut are shaped apart, so a ligature or a kerning pair across it is
/// lost, and the rest of that line sits that much off. No other cut gives up anything, and no
/// cut ever gives up 1 or 2: where the fonts or the script are settled nowhere in the window
/// (emoji and spaces without a letter, or digits and spaces before the paragraph's first
/// letter), the chunk runs on to the first boundary where they are, however far.
///
/// # Which cut
///
/// For a chunk from `start`, the first of these that exists:
/// 1. an exact cut in the window, `max / 2` to `max` bytes from `start`. Of several, the one
///    whose preceding bytes hash lowest ([`cut_hash`]): the choice depends on the text around
///    it, not on where the chunk starts, so after an edit the chunks fall back into step at
///    the next unchanged choice and the rest of the paragraph comes from the cache. (Ends
///    nearest fixed marks would move with every inserted byte and reshape everything after
///    the edit.)
/// 2. the last exact cut before the window;
/// 3. the first exact cut in the `max` bytes after the window;
/// 4. the end of the paragraph, when it is within `2 * max` bytes of `start`;
/// 5. a forced cut ([`forced_end`]).
///
/// The cost is linear in the paragraph. A chunk looks at the `2 * max` bytes from its start,
/// at its own length, and at `max` bytes more when it is forced. A chunk that ends before its
/// window does leaves no exact cut in the rest of that window, and a forced one no boundary
/// with settled fonts, so any three chunks in a row cover more than `max` bytes. Each look at
/// a cut walks back over at most [`MAX_NEUTRAL_WALK`] graphemes.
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

/// Whether a cut at `b` is exact: shaping `text` in two chunks there gives what shaping it
/// whole gives (see the invariant on [`chunk_ends`]). `settled` is
/// [`script_settled_from`] of `text`.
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

/// Whether the fonts are settled at the grapheme boundary `b` (rule 2 of [`chunk_ends`]):
/// looking back over plain graphemes, the first other one is text.
fn text_before(text: &str, b: usize) -> bool {
    plain_tail(text, b).is_some()
}

/// How a grapheme counts when looking back from a cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// Spaces and ASCII punctuation. After text they take its font or the primary font.
    Plain,
    /// Starts with a letter or a digit and is not an emoji: drawn from a text font.
    Text,
    /// Emoji, symbols and the other neutral characters, whose font (or the font of what
    /// follows them) may hang on text further on.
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

/// How many plain graphemes lie between the last text grapheme before `b` and `b`; `None`
/// when the first grapheme before them is not text, or when there are
/// [`MAX_NEUTRAL_WALK`] of them or more.
fn plain_tail(text: &str, b: usize) -> Option<usize> {
    // A pictograph ends an emoji cluster. Asking here keeps the walk from finding where a
    // flag starts, which counts every regional indicator before it.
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

/// How many plain graphemes a cut may have between it and the text before it. The bound
/// keeps the look back from a cut, and so chunk finding, linear.
const MAX_NEUTRAL_WALK: usize = 64;

/// Han, kana and Hangul syllables: scripts written without spaces whose characters shape
/// alone.
fn is_ideograph(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}'
        | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}')
}

/// A character that is an emoji by itself (Emoji_Presentation, a regional indicator) or
/// only ever part of one (a joiner, VS16, a keycap or skin-tone mark): never a letter, so no
/// text font pairs it with one.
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
/// [`chunk_ends`]. The result lies after `start`. `settled` is [`script_settled_from`] of
/// `text`.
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

/// A forced cut for a chunk from `start` (the exception of [`chunk_ends`]): the last
/// grapheme boundary within `max` bytes where the fonts are settled ([`text_before`]) and the
/// script is (at or after `settled`, [`script_settled_from`] of `text`).
///
/// With none in those bytes, the chunk runs on to the first such boundary after them. Text
/// has only just begun there, so the `max` bytes from it get one more look: the chunk ends
/// at the first exact cut among them, else at the paragraph's end if that is among them, and
/// only then at that boundary.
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
    /// Cuts looked at plus bytes walked by chunk finding on this thread, for the test that
    /// its cost is linear.
    static WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Wipes of shaped and laid-out text on this thread, by [`Wiped`], for the tests that each
    /// path wipes.
    static WIPES: std::cell::Cell<[usize; WIPED_KINDS]> =
        const { std::cell::Cell::new([0; WIPED_KINDS]) };
}

/// Zeroes the room of `v` past its length: the slots a `retain` moved entries down from, or an
/// `append` moved them out of, still hold bitwise copies of entries that are alive elsewhere or
/// were dropped (and wiped) in place. The entries are not `Copy`, so [`wipe_vec`] cannot reach
/// them: each slot is overwritten with zero bytes (`MaybeUninit::zeroed`, no `unsafe`), and the
/// barrier keeps the writes from being removed as dead stores before the block is freed.
fn wipe_spare<T>(v: &mut Vec<T>) {
    let spare = v.spare_capacity_mut();
    if spare.is_empty() {
        return;
    }
    for slot in spare.iter_mut() {
        *slot = std::mem::MaybeUninit::zeroed();
    }
    zeroize::optimization_barrier(&*spare);
    #[cfg(test)]
    count_list_wipe(std::mem::size_of_val(&*spare));
}

/// `v.retain(keep)`, then the room it leaves is zeroed when anything was removed
/// ([`wipe_spare`]).
fn retain_wiping<T>(v: &mut Vec<T>, keep: impl FnMut(&T) -> bool) {
    let before = v.len();
    v.retain(keep);
    if v.len() < before {
        wipe_spare(v);
    }
}

/// Makes room in `v` for `more` more entries that are not `Copy`: when it has none the
/// entries move to a larger block and the room the old block keeps is zeroed ([`wipe_spare`])
/// before it is freed, where `Vec`'s growth would free it with the entries' bytes in it.
fn reserve_entries<T>(v: &mut Vec<T>, more: usize) {
    if v.capacity() - v.len() >= more {
        return;
    }
    let room = v
        .len()
        .saturating_add(more)
        .max(v.capacity().saturating_mul(2))
        .max(4);
    let mut bigger = Vec::with_capacity(room);
    bigger.append(v);
    wipe_spare(v);
    *v = bigger;
}

#[cfg(test)]
thread_local! {
    /// The bytes [`wipe_vec`] overwrote on this thread, spare room included.
    static LIST_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts one list wiped (test builds only): `bytes` is its whole block.
#[cfg(test)]
fn count_list_wipe(bytes: usize) {
    count_wipe(Wiped::List);
    let _ = LIST_BYTES.try_with(|b| b.set(b.get() + bytes));
}

/// The lists [`wipe_vec`] wiped on this thread so far and the bytes of their blocks, for the
/// tests of the rasteriser's lists.
#[cfg(test)]
pub(crate) fn list_wipes() -> (usize, usize) {
    (
        wipes()[Wiped::List as usize],
        LIST_BYTES.with(std::cell::Cell::get),
    )
}

/// What a wipe overwrote, for the test counter.
#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) enum Wiped {
    /// A [`TextLayout`] (its own wipe; its lists count as [`Wiped::List`]).
    Layout,
    /// A [`Para`] (its own wipe; its run and lists count on their own).
    Para,
    /// A [`Run`] ([`Run::wipe`]; its glyph list counts as [`Wiped::List`]).
    Run,
    /// One list ([`wipe_vec`]). The last kind: [`WIPED_KINDS`] counts from it.
    List,
}

/// How many kinds [`Wiped`] has.
#[cfg(test)]
const WIPED_KINDS: usize = Wiped::List as usize + 1;

/// Counts one wipe on this thread. `try_with`: a layout may drop while the thread's locals are
/// torn down.
#[cfg(test)]
pub(crate) fn count_wipe(what: Wiped) {
    let _ = WIPES.try_with(|w| {
        let mut n = w.get();
        n[what as usize] += 1;
        w.set(n);
    });
}

/// How many wipes of each kind ran on this thread so far, in [`Wiped`] order.
#[cfg(test)]
fn wipes() -> [usize; WIPED_KINDS] {
    WIPES.with(std::cell::Cell::get)
}

/// Byte length of the hard-break character(s) that end `paragraph`.
fn terminator_len(paragraph: &str) -> usize {
    if paragraph.ends_with("\r\n") {
        return 2;
    }
    match paragraph.chars().next_back() {
        Some('\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}') => {
            paragraph.chars().next_back().map_or(0, char::len_utf8)
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
