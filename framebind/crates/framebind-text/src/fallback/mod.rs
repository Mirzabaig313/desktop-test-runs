//! The font fallback chain: the primary font, then fallback fonts tried in order.
//!
//! Fallback fonts are read lazily. A font is first read when a character is not in any font
//! before it; its coverage (the code points its `cmap` maps) is kept from then on. When it
//! covers the character it stays loaded; otherwise its bytes are dropped at once, so a
//! character that no font has costs one read of each remaining file, once, and not the
//! memory of every font on the system.
//!
//! Those reads happen on the thread that lays text out, unless
//! [`FontCollection::read_in_background`] hands them to a worker thread; text then draws with
//! the primary font until the worker answers, and is laid out again.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc;
use std::time::Duration;

use read_fonts::types::GlyphId;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroize;

use crate::font::{Font, FontData, TextError, find_postscript};
use crate::fonts_xml::{self, FontEntry};
use crate::unwind::drop_panic_payload;

mod chain;
mod cmap;
mod script;

use cmap::Subtable;
use script::push_run;
pub(crate) use script::{Carry, TextRun, script_settled_from};

pub use chain::{ChainFont, FaceName};

/// Reads a font file named in `fonts.xml` or by a [`ChainFont`], by its file name as written
/// there; `None` when the file is missing or unreadable. The caller decides where files live and which names it
/// accepts.
type FontLoader = Box<dyn FnMut(&str) -> Option<FontData> + Send>;

/// Sorted, disjoint, inclusive ranges of the code points a font maps to a real glyph.
struct Coverage(Vec<(u32, u32)>);

/// One past the last Unicode scalar value.
const CODE_SPACE: usize = 0x11_0000;

/// The most code points looked up per format 0, 6 or 10 subtable: formats 0 and 6 name at most
/// 65,536 and stay within it.
const MAX_LOOKUPS: usize = 1 << 17;

impl Coverage {
    /// Collects into one fixed bitset of 136 KiB, two when the font has a `DMAP` table, freed on
    /// return; code points above U+10FFFF are ignored. The `cmap` is read from the font's model,
    /// in its panic boundary: a panic retires the font, and a retired font covers nothing.
    ///
    /// A code point is covered when the shaper maps it to a glyph other than `.notdef`, so the
    /// fallback never picks a font for a character it draws as `.notdef`: harfrust maps every
    /// character through the one subtable read-fonts' `best_subtable` chooses
    /// ([`cmap::mark_chosen`]), with the symbol subtable's retry at U+F000 more for U+0000 to
    /// U+00FF and a Mac Roman subtable's lookup by Mac Roman byte, and through a `DMAP` table's
    /// chosen subtable first, falling back to the `cmap`'s where it maps no glyph. Coverage is
    /// smaller than what the shaper maps, never larger, in four cases: groups or segments that
    /// are not sorted and disjoint cover nothing, glyph ids above 0xFFFF are no glyph, a format
    /// 10 subtable covers only its first [`MAX_LOOKUPS`] code points, and harfrust's own
    /// remapping of the Arabic letters of a legacy symbol font (an `OS/2` version 0 table with
    /// page 0xB2 or 0xB3) is not read.
    ///
    /// The work is bounded by the table's length, whatever it holds: one subtable of each
    /// table is read, its groups and segments fit in the table, and its lookups stay within
    /// the 16-bit range or [`MAX_LOOKUPS`].
    ///
    /// Formats 12 and 13 are read here, group by group, and never looked up one code point at
    /// a time: one group from 0 to 0xFFFFFFFF in a hostile font would be four billion lookups
    /// on the UI thread. A group becomes one range, clamped to Unicode and to glyph ids
    /// 1..=0xFFFF. Format 4's segments are read here too (32,767 segments may each span the
    /// 16-bit range), and each code point of a segment is looked up through read-fonts'
    /// `Cmap4`, as the shaper looks it up. Formats 0, 6 and 10 are looked up through
    /// read-fonts' types.
    fn of(font: &Font) -> Coverage {
        font.call(|model| {
            use read_fonts::TableProvider;
            let tables = model.tables();
            let mut bits = vec![0u64; CODE_SPACE / 64];
            if let Ok(cmap) = tables.cmap() {
                cmap::mark_chosen(&cmap, &mut bits);
            }
            // The symbol rule of each table reads back only that table's bits.
            if let Ok(dmap) = tables.dmap() {
                let mut first = vec![0u64; CODE_SPACE / 64];
                cmap::mark_chosen(&dmap.as_cmap(), &mut first);
                for (word, more) in bits.iter_mut().zip(first) {
                    *word |= more;
                }
            }
            Coverage(ranges_from_bits(&bits))
        })
        .unwrap_or(Coverage(Vec::new()))
    }

    fn has(&self, c: char) -> bool {
        let c = u32::from(c);
        let i = self.0.partition_point(|r| r.1 < c);
        self.0.get(i).is_some_and(|r| r.0 <= c)
    }

    /// Whether the font has every character of `cluster` that needs a glyph.
    fn has_all(&self, cluster: &str) -> bool {
        needed(cluster).all(|c| self.has(c))
    }
}

/// A coverage holds code point ranges only, nothing of the model that read them.
impl crate::font::Detached for Coverage {}

/// Sets the bits of the code points the subtable `sub`, read at `offset` in the `cmap` table
/// `raw`, maps to a real glyph, within the bounds [`Coverage::of`] states.
fn mark_subtable(raw: &[u8], offset: usize, sub: Subtable<'_>, bits: &mut [u64]) {
    // One lookup: `c`'s bit is set when it maps to a glyph other than 0.
    let mut mark = |c: u32, glyph: Option<GlyphId>| {
        cmap_work(1);
        if (c as usize) < CODE_SPACE && glyph.is_some_and(|g| g.to_u32() != 0) {
            bits[c as usize / 64] |= 1 << (c % 64);
        }
    };
    match sub {
        Subtable::Groups { many_to_one } => cmap_groups(raw, offset, many_to_one, bits),
        Subtable::Segments(table) => {
            for (lo, hi) in format4_segments(raw, offset) {
                for c in lo..=hi {
                    mark(c, table.map_codepoint(c));
                }
            }
        }
        // The code points each names, at most MAX_LOOKUPS: format 0 those with a glyph other
        // than 0, format 6 those within 16 bits, format 10 those within 32.
        Subtable::Bytes(table) => {
            let glyphs = table.glyph_id_array().iter();
            let named = glyphs.enumerate().filter(|&(_, &g)| g != 0);
            for (c, _) in named.take(MAX_LOOKUPS) {
                let c = c as u32;
                mark(c, table.map_codepoint(c));
            }
        }
        Subtable::Trimmed(table) => {
            let first = table.first_code();
            let named = (0..table.glyph_id_array().len())
                .map_while(|i| first.checked_add(u16::try_from(i).ok()?));
            for c in named.take(MAX_LOOKUPS) {
                mark(u32::from(c), table.map_codepoint(c));
            }
        }
        Subtable::TrimmedArray(table) => {
            let first = table.start_char_code();
            let named = (0..table.glyph_id_array().len())
                .map_while(|i| first.checked_add(u32::try_from(i).ok()?));
            for c in named.take(MAX_LOOKUPS) {
                mark(c, table.map_codepoint(c));
            }
        }
    }
}

/// The big-endian `u16` at `at` in `t`, if it is there.
fn be16(t: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        t.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

/// The big-endian `u32` at `at` in `t`, if it is there.
fn be32(t: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        t.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// Sets the bits of the code points with a real glyph in the format 12 (`many_to_one` false)
/// or 13 subtable at `start` in the raw `cmap` table, clamped to Unicode and to glyph ids
/// 1..=0xFFFF (a shaped run keeps 16-bit glyph ids; a larger one is no glyph). Sets none when
/// the subtable's groups run past the table, or are not in ascending order without overlaps.
fn cmap_groups(cmap: &[u8], start: usize, many_to_one: bool, bits: &mut [u64]) {
    let Some(count) = start
        .checked_add(12)
        .and_then(|at| be32(cmap, at))
        .map(|n| n as usize)
    else {
        return;
    };
    let first = start.saturating_add(16);
    let entries = count.checked_mul(12);
    let fits = entries
        .and_then(|len| first.checked_add(len))
        .is_some_and(|end| end <= cmap.len());
    if !fits {
        return;
    }
    const LAST: u64 = CODE_SPACE as u64 - 1;
    const MAX_GLYPH: u64 = 0xFFFF;
    // Lookups binary-search the groups: unless they are sorted and disjoint, the coverage
    // read here would not be what a lookup finds, so such a subtable covers nothing.
    let mut prev_end: Option<u32> = None;
    for g in 0..count {
        cmap_work(1);
        let at = first + 12 * g;
        let (Some(lo), Some(hi)) = (be32(cmap, at), be32(cmap, at + 4)) else {
            return;
        };
        if lo > hi || prev_end.is_some_and(|end| lo <= end) {
            return;
        }
        prev_end = Some(hi);
    }
    for g in 0..count {
        cmap_work(1);
        let at = first + 12 * g;
        let (Some(lo), Some(hi), Some(glyph)) =
            (be32(cmap, at), be32(cmap, at + 4), be32(cmap, at + 8))
        else {
            return;
        };
        let (lo, hi, glyph) = (u64::from(lo), u64::from(hi), u64::from(glyph));
        let (lo, hi) = if many_to_one {
            // Every code point of the group maps to `glyph`.
            if glyph == 0 || glyph > MAX_GLYPH {
                continue;
            }
            (lo, hi)
        } else {
            // Code point `lo + k` maps to `glyph + k`: keep k where that is 1..=0xFFFF.
            if glyph > MAX_GLYPH {
                continue;
            }
            (lo + u64::from(glyph == 0), hi.min(lo + (MAX_GLYPH - glyph)))
        };
        let hi = hi.min(LAST);
        // Both fit in u32 now: `lo <= hi <= LAST`. The groups are disjoint, so the words set
        // add up to at most the bitset plus one per group.
        if lo <= hi {
            set_bits(bits, lo as u32, hi as u32);
        }
    }
}

/// The (start, end) code point pairs of the format 4 subtable at `start` in the raw `cmap`
/// table, read from its `startCode` and `endCode` arrays. Empty when they run past the table,
/// or unless every segment is in order and comes after the one before: lookups binary-search
/// the segments, so, as for format 12 groups, others would cover what a lookup cannot find.
/// Disjoint segments within 16 bits add up to at most 65,536 code points.
fn format4_segments(cmap: &[u8], start: usize) -> impl Iterator<Item = (u32, u32)> {
    let count = start
        .checked_add(6)
        .and_then(|at| be16(cmap, at))
        .map_or(0, |x2| usize::from(x2 / 2));
    // endCode, a pad, startCode, idDelta and idRangeOffset: 8 bytes per segment.
    let ends = start.saturating_add(14);
    let starts = ends + 2 * count + 2;
    let fits = starts
        .checked_add(6 * count)
        .is_some_and(|end| end <= cmap.len());
    let segment = move |k: usize| -> Option<(u32, u32)> {
        Some((
            u32::from(be16(cmap, starts + 2 * k)?),
            u32::from(be16(cmap, ends + 2 * k)?),
        ))
    };
    let mut ok = fits;
    let mut prev_end: Option<u32> = None;
    for k in 0..if ok { count } else { 0 } {
        cmap_work(1);
        match segment(k) {
            Some((lo, hi)) if lo <= hi && prev_end.is_none_or(|end| lo > end) => {
                prev_end = Some(hi);
            }
            _ => {
                ok = false;
                break;
            }
        }
    }
    (0..if ok { count } else { 0 }).filter_map(segment)
}

/// Counts a unit of work reading a `cmap` (the chosen subtable, a group or segment, a lookup),
/// for tests of its bound; nothing outside tests. The walk over the encoding records is
/// read-fonts' own `best_subtable`, bounded by the pre-pass's record limit.
fn cmap_work(n: u64) {
    #[cfg(test)]
    CMAP_WORK.with(|w| w.set(w.get() + n));
    #[cfg(not(test))]
    let _ = n;
}

#[cfg(test)]
thread_local! {
    /// The work [`Coverage::of`] has done on this thread (see [`cmap_work`]).
    static CMAP_WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Whether bit `c` (below [`CODE_SPACE`]) is set.
fn has_bit(bits: &[u64], c: u32) -> bool {
    bits[c as usize / 64] & (1 << (c % 64)) != 0
}

/// Sets bits `lo..=hi` (`hi` below [`CODE_SPACE`]) a word at a time.
fn set_bits(bits: &mut [u64], lo: u32, hi: u32) {
    let (lo, hi) = (lo as usize, hi as usize);
    for (w, word) in bits.iter_mut().enumerate().take(hi / 64 + 1).skip(lo / 64) {
        let from = if w == lo / 64 { lo % 64 } else { 0 };
        let to = if w == hi / 64 { hi % 64 } else { 63 };
        // Bits `from..=to` of the word.
        *word |= (u64::MAX >> (63 - to)) & (u64::MAX << from);
    }
}

/// The inclusive runs of set bits, bit `n` being code point `n`.
fn ranges_from_bits(bits: &[u64]) -> Vec<(u32, u32)> {
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for (w, &word) in bits.iter().enumerate() {
        let mut rest = word;
        while rest != 0 {
            let c = (w * 64) as u32 + rest.trailing_zeros();
            match ranges.last_mut() {
                Some(r) if r.1 + 1 == c => r.1 = c,
                _ => ranges.push((c, c)),
            }
            rest &= rest - 1;
        }
    }
    ranges.shrink_to_fit();
    ranges
}

enum State {
    /// The primary font, kept in [`FontCollection::primary`].
    Primary(Coverage),
    /// Not read yet.
    Unread,
    /// Asked of the worker (see [`FontCollection::read_in_background`]), not answered yet.
    Pending,
    /// The file is missing or is not a usable font; never read again.
    Missing,
    /// Read once for its coverage; its bytes were dropped because nothing needed it.
    Probed(Coverage),
    /// Probed, and now being read again on the worker because a cluster needs it.
    Loading(Coverage),
    Loaded(Font, Coverage),
}

pub(crate) struct Slot {
    pub file: String,
    /// The face of `file`. Meaningless while `name` is set.
    pub index: u32,
    /// The PostScript name of the face (see [`FaceName::PostScript`]), found in `file` when it
    /// is first read.
    name: Option<String>,
    /// The script hints the family's `lang` tags give (see [`Hint`]), worked out once when the
    /// chain is built: a lookup tests them for every character the primary font lacks.
    hints: Hint,
    state: State,
    /// Known, from a read, to have no color glyphs that can be drawn (see
    /// [`crate::font::ColorFormat::has_color`]); such an emoji font is used only when no color
    /// one has the emoji.
    outline_only: bool,
}

impl Slot {
    fn new(
        file: &str,
        face: &FaceName,
        langs: &[String],
        state: State,
        outline_only: bool,
    ) -> Slot {
        let (index, name) = match face {
            FaceName::Index(index) => (*index, None),
            FaceName::PostScript(name) => (0, Some(name.clone())),
        };
        Slot {
            file: file.to_owned(),
            index,
            name,
            hints: Hint::of_langs(langs),
            state,
            outline_only,
        }
    }

    fn fits(&self, hint: Hint) -> bool {
        self.hints.0 & hint.0 != 0
    }

    /// What the slot's font covers; nothing once a loaded font is retired.
    fn coverage(&self) -> Option<&Coverage> {
        match &self.state {
            State::Loaded(font, _) if font.is_retired() => None,
            State::Primary(c) | State::Probed(c) | State::Loading(c) | State::Loaded(_, c) => {
                Some(c)
            }
            State::Unread | State::Pending | State::Missing => None,
        }
    }

    pub(crate) fn is_loaded(&self) -> bool {
        match &self.state {
            State::Primary(_) => true,
            State::Loaded(font, _) => !font.is_retired(),
            _ => false,
        }
    }

    /// Whether the slot holds a font that a panic in a call into its model retired.
    fn is_retired(&self) -> bool {
        matches!(&self.state, State::Loaded(font, _) if font.is_retired())
    }

    /// Makes a slot whose font is retired missing, dropping the font and its bytes: it is
    /// never read again (a primary font is not in a slot's state, and stays).
    fn forget_if_retired(&mut self) {
        if self.is_retired() {
            self.state = State::Missing;
        }
    }

    fn is_emoji(&self) -> bool {
        self.fits(Hint::EMOJI)
    }

    /// Drops a loaded font's bytes, keeping its coverage; a retired font's slot becomes
    /// missing instead, so it is not read again.
    fn release(&mut self) {
        if let State::Loaded(font, c) = std::mem::replace(&mut self.state, State::Missing)
            && !font.is_retired()
        {
            self.state = State::Probed(c);
        }
    }
}

/// The outcome of a lookup that may have to wait for the worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    Font(u32),
    None,
    /// A font earlier in the order has not been read yet; the worker is reading it.
    Pending,
}

/// Where fallback font files are read.
enum Source {
    /// Nowhere: [`FontCollection::single`].
    None,
    /// On the thread that lays text out, when a lookup first needs the file.
    Inline(FontLoader),
    /// On a worker thread (see [`FontCollection::read_in_background`]).
    Worker(Worker),
}

/// The UI side of the font reading thread.
struct Worker {
    scans: mpsc::Sender<Scan>,
    results: mpsc::Receiver<Vec<(usize, Outcome)>>,
}

/// A run of slots for the worker to read in order, as a lookup on the UI thread would: the
/// first that has every character of `need` (with `color`, and can draw in color) is kept
/// loaded, the ones before it are kept as coverage only, and the ones after it are not read.
/// An empty `need` keeps the first readable slot (a font whose coverage is already known).
/// Without `keep` nothing is kept loaded: every slot is read for its coverage only (for a
/// sensitive text, whose characters never go to the worker).
struct Scan {
    slots: Vec<Wanted>,
    need: String,
    color: bool,
    keep: bool,
}

struct Wanted {
    slot: usize,
    file: String,
    index: u32,
    name: Option<String>,
    /// The file's bytes, when the UI side already holds them (another face of a loaded `.ttc`).
    shared: Option<FontData>,
}

enum Outcome {
    /// Its coverage, and whether it is outline-only.
    Loaded(Font, Coverage, bool),
    Probed(Coverage, bool),
    Missing,
    /// Not read: a slot before it was the one.
    Skipped,
}

/// The bytes of `file`: `shared`, else the file read last, else from the loader (letting the
/// file read last go first, so at most one large file is in memory at a time).
fn fetch(
    load: &mut FontLoader,
    recent: &mut Option<(String, FontData)>,
    file: &str,
    shared: Option<FontData>,
) -> Option<FontData> {
    let bytes = shared
        .or_else(|| {
            recent
                .as_ref()
                .filter(|(f, _)| f == file)
                .map(|(_, b)| b.clone())
        })
        .or_else(|| {
            *recent = None;
            load(file)
        })?;
    *recent = Some((file.to_owned(), bytes.clone()));
    Some(bytes)
}

/// A face of `bytes` (the one called `name` when that is given, else face `index`), its
/// coverage and whether it is outline-only. `None` when no face has the name or the face does
/// not open.
fn open(bytes: FontData, index: u32, name: Option<&str>) -> Option<(Font, Coverage, bool)> {
    let index = match name {
        Some(name) => find_postscript(&bytes, name)?,
        None => index,
    };
    let font = Font::from_data(bytes, index).ok()?;
    let coverage = Coverage::of(&font);
    let outline_only = !font.color_format().has_color();
    Some((font, coverage, outline_only))
}

/// How long the worker keeps the file it read last while no scan comes: long enough for the
/// next scan of one lookup (the bytes of a face it just probed), short enough not to hold a
/// 32 MB file for the rest of the session.
const RECENT_HOLD: Duration = Duration::from_secs(2);

/// The worker thread: answers scans until the collection (and its sender) is gone. It keeps
/// the file it read last for `hold` ([`RECENT_HOLD`] outside tests).
fn work(
    mut load: FontLoader,
    hold: Duration,
    scans: &mpsc::Receiver<Scan>,
    results: &mpsc::Sender<Vec<(usize, Outcome)>>,
    notify: &(dyn Fn() + Send),
) {
    let mut recent: Option<(String, FontData)> = None;
    loop {
        // Wake after the hold only to let go of a held file; with nothing held, sleep until
        // the next scan (an idle app does not wake this thread every two seconds).
        let next = if recent.is_some() {
            scans.recv_timeout(hold)
        } else {
            scans
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        };
        let mut scan = match next {
            Ok(scan) => scan,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                recent = None;
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        let mut found = false;
        let mut out = Vec::with_capacity(scan.slots.len());
        for w in std::mem::take(&mut scan.slots) {
            if found {
                out.push((w.slot, Outcome::Skipped));
                continue;
            }
            let opened = fetch(&mut load, &mut recent, &w.file, w.shared)
                .and_then(|bytes| open(bytes, w.index, w.name.as_deref()));
            let outcome = match opened {
                Some((font, coverage, outline_only)) => {
                    found = scan.keep
                        && (scan.need.is_empty() || coverage.has_all(&scan.need))
                        && !(scan.color && outline_only);
                    if found {
                        Outcome::Loaded(font, coverage, outline_only)
                    } else {
                        Outcome::Probed(coverage, outline_only)
                    }
                }
                None => Outcome::Missing,
            };
            out.push((w.slot, outcome));
        }
        // The characters looked up are text the user wrote: not kept past their scan.
        scan.need.zeroize();
        // `recent` stays for the next scan (see RECENT_HOLD): it holds font bytes, not user
        // data, and at most one file.
        if results.send(out).is_err() {
            return;
        }
        notify();
    }
}

/// An ordered font list: the primary font (id 0), then the fallbacks. Text is split into runs,
/// and each grapheme cluster goes to the first font that has all of its characters (see
/// `FontCollection::itemise`).
pub struct FontCollection {
    primary: Font,
    /// Slot 0 is the primary font; a glyph's font id is its slot index.
    pub(crate) slots: Vec<Slot>,
    source: Source,
    /// Paragraphs shaped by line layout, and slots looked at by fallback lookups (test
    /// diagnostics for the cost of laying out long text).
    #[cfg(test)]
    pub(crate) paragraphs_shaped: usize,
    #[cfg(test)]
    pub(crate) slot_checks: usize,
    /// The layout in progress is of sensitive text (see [`crate::TextStyle::sensitive`]):
    /// scans carry none of its characters.
    sensitive: bool,
    /// A font retired while it shaped or was rasterised, and no [`FontCollection::poll`] has
    /// answered for it since: text laid out with it lost that font's glyphs and is laid out
    /// again.
    retired_unseen: bool,
    /// The `need` of every scan sent (a test diagnostic).
    #[cfg(test)]
    pub(crate) asked: Vec<String>,
}

impl FontCollection {
    /// The fallback chain from an Android `fonts.xml` (the 12 to 15 format):
    /// - the primary font is the regular (400, upright) font of the family named `sans-serif`
    ///   (or of the first family when none has that name);
    /// - then each unnamed family in file order, by its regular font, skipping
    ///   `variant="elegant"` families (the compact ones suit UI line heights) and the
    ///   serif-only `fallbackFor` fonts;
    /// - with `prefer_lang` (a BCP 47 tag such as `"ja-JP"` or `"zh-Hant-HK"`, or just a
    ///   language), families whose `lang` has the same language move to the front of the
    ///   fallbacks, keeping their order. For Chinese, Traditional (`zh-Hant`) families come first
    ///   for a Hant script or a TW, HK or MO region, and Simplified (`zh-Hans`) ones otherwise.
    ///   That puts the right CJK face first on a Japanese, Korean or Chinese phone.
    ///
    /// `load` reads a font file by the name `fonts.xml` gives, as owned bytes (`Vec<u8>`) or
    /// as [`FontData`] held by something else (a platform's mapping of the file). Only the
    /// primary font is read now; fallbacks are read when text first needs them, on the
    /// calling thread unless [`FontCollection::read_in_background`] moves that to a worker.
    ///
    /// # Errors
    /// [`TextError::BadFontList`] when the file is malformed or its default font cannot be
    /// read, [`TextError::BadFont`] when that font does not parse. The caller then falls back to
    /// [`FontCollection::single`].
    pub fn from_fonts_xml<D: Into<FontData>>(
        xml: &str,
        prefer_lang: Option<&str>,
        mut load: impl FnMut(&str) -> Option<D> + Send + 'static,
    ) -> Result<Self, TextError> {
        let families = fonts_xml::parse(xml).map_err(|_| TextError::BadFontList)?;
        let default = families
            .iter()
            .find(|f| f.name.as_deref() == Some("sans-serif"))
            .or_else(|| families.first())
            .ok_or(TextError::BadFontList)?;
        let main = regular(&default.fonts).ok_or(TextError::BadFontList)?;
        let mut fallbacks: Vec<ChainFont> = families
            .iter()
            .filter(|f| f.name.is_none() && f.variant.as_deref() != Some("elegant"))
            .filter_map(|f| {
                let e = regular(&f.fonts)?;
                Some(ChainFont::new(
                    e.file.clone(),
                    FaceName::Index(e.index),
                    f.langs.clone(),
                ))
            })
            .collect();
        if let Some(pref) = prefer_lang.and_then(LocalePref::parse) {
            chain::sort_by_locale(&mut fallbacks, &pref);
        }
        let fallbacks = chain::dedupe(fallbacks, chain::Duplicates::Drop);
        let primary = ChainFont::new(
            main.file.clone(),
            FaceName::Index(main.index),
            default.langs.clone(),
        );
        Self::assemble(
            primary,
            fallbacks,
            Box::new(move |file| load(file).map(Into::into)),
        )
    }

    /// One font and no fallback: characters it lacks are its `.notdef`.
    pub fn single(font: Font) -> Self {
        let coverage = Coverage::of(&font);
        let outline_only = !font.color_format().has_color();
        FontCollection {
            primary: font,
            slots: vec![Slot::new(
                "",
                &FaceName::Index(0),
                &[],
                State::Primary(coverage),
                outline_only,
            )],
            source: Source::None,
            #[cfg(test)]
            paragraphs_shaped: 0,
            #[cfg(test)]
            slot_checks: 0,
            sensitive: false,
            retired_unseen: false,
            #[cfg(test)]
            asked: Vec::new(),
        }
    }

    /// Reads fallback fonts on a worker thread from now on, so the UI thread never waits for
    /// a font file (the CJK collection alone is about 32 MB, and a character no font has reads
    /// every remaining file once).
    ///
    /// A lookup that needs a file not read yet asks the worker for it, in chain order, and
    /// meanwhile gives the cluster to the primary font, which draws it (or its `.notdef`). The
    /// worker calls `notify` (on its own thread) after each answer; the host then calls
    /// [`FontCollection::poll`] (through [`crate::TextPainter::poll_fonts`]) on the UI thread,
    /// and when that is true lays every text out again. While [`FontCollection::is_pending`],
    /// an answer is still to come.
    ///
    /// The worker is sent the characters it must find a font for, so it can keep the font that
    /// has them; for a [`TextStyle::sensitive`](crate::TextStyle::sensitive) text it is sent
    /// none, only which files to scan for coverage. The thread is named `font-reader` and runs
    /// until the collection is dropped, or until the loader or `notify` panics: that panic is
    /// caught on the worker, not re-raised, and ends it, and [`FontCollection::poll`] then
    /// counts the fonts it owed as missing.
    ///
    /// Does nothing for a [`FontCollection::single`], or when called twice.
    ///
    /// # Errors
    /// [`TextError::Io`] when the thread cannot be started. The loader is gone then, and
    /// fallback fonts are never read: text the primary font lacks draws as `.notdef`.
    pub fn read_in_background(
        &mut self,
        notify: impl Fn() + Send + 'static,
    ) -> Result<(), TextError> {
        self.read_in_background_holding(notify, RECENT_HOLD)
    }

    /// [`FontCollection::read_in_background`] with the worker keeping the file it read last for
    /// `hold`: tests that count file reads pass a hold no slow machine outlasts.
    fn read_in_background_holding(
        &mut self,
        notify: impl Fn() + Send + 'static,
        hold: Duration,
    ) -> Result<(), TextError> {
        let Source::Inline(_) = self.source else {
            return Ok(());
        };
        let Source::Inline(load) = std::mem::replace(&mut self.source, Source::None) else {
            return Ok(());
        };
        let (scans, scan_rx) = mpsc::channel::<Scan>();
        let (result_tx, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("font-reader".to_owned())
            .spawn(move || {
                // `load` and `notify` are the host's code: a panic in either ends the worker,
                // and its payload is dropped here, never left in the thread's result.
                let worked = catch_unwind(AssertUnwindSafe(|| {
                    work(load, hold, &scan_rx, &result_tx, &notify);
                }));
                if let Err(payload) = worked {
                    drop_panic_payload(payload);
                }
            })
            .map_err(|e| TextError::Io(e.kind()))?;
        self.source = Source::Worker(Worker { scans, results });
        Ok(())
    }

    /// Takes the worker's answers. True when any arrived, or when a font retired while it
    /// shaped or was rasterised since the last call (a panic in a call into its model retires
    /// a font, and its text goes to the next font from then on): lookups may now give other
    /// fonts, so every text should be laid out again. Cheap when there is nothing; false
    /// without a worker or a retirement.
    pub fn poll(&mut self) -> bool {
        let retired = std::mem::take(&mut self.retired_unseen);
        let Source::Worker(worker) = &self.source else {
            return retired;
        };
        let mut changed = retired;
        loop {
            match worker.results.try_recv() {
                Ok(batch) => {
                    changed = true;
                    for (i, outcome) in batch {
                        let Some(slot) = self.slots.get_mut(i) else {
                            continue;
                        };
                        slot.state = match outcome {
                            // Retired between its read and now: never used.
                            Outcome::Loaded(font, ..) if font.is_retired() => State::Missing,
                            Outcome::Loaded(font, coverage, outline_only) => {
                                slot.outline_only = outline_only;
                                State::Loaded(font, coverage)
                            }
                            Outcome::Probed(coverage, outline_only) => {
                                slot.outline_only = outline_only;
                                State::Probed(coverage)
                            }
                            Outcome::Missing => State::Missing,
                            Outcome::Skipped => State::Unread,
                        };
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    // The worker is gone (it panicked): nothing pending will be answered, so
                    // those fonts count as missing, and nothing more is asked.
                    for slot in &mut self.slots {
                        slot.state = match std::mem::replace(&mut slot.state, State::Missing) {
                            State::Pending => State::Missing,
                            State::Loading(c) => State::Probed(c),
                            other => other,
                        };
                    }
                    self.source = Source::None;
                    return true;
                }
            }
        }
        changed
    }

    /// Notes that a font retired while it shaped or was rasterised: the next
    /// [`FontCollection::poll`] answers true.
    pub(crate) fn note_retired(&mut self) {
        self.retired_unseen = true;
    }

    /// Whether [`FontCollection::poll`] owes a true for a retired font.
    pub(crate) fn has_unseen_retirement(&self) -> bool {
        self.retired_unseen
    }

    /// Whether the worker still owes an answer (see [`FontCollection::read_in_background`]).
    pub fn is_pending(&self) -> bool {
        self.slots
            .iter()
            .any(|s| matches!(s.state, State::Pending | State::Loading(_)))
    }

    pub(crate) fn primary(&self) -> &Font {
        &self.primary
    }

    /// Drops the shape plans of every font: which scripts a font kept plans for tells what
    /// kinds of text it shaped.
    pub(crate) fn clear_shape_plans(&self) {
        self.primary.shape_plans().clear();
        for slot in &self.slots {
            if let State::Loaded(font, _) = &slot.state {
                font.shape_plans().clear();
            }
        }
    }

    /// Parses the model of every font again (see `Font::renew_model`).
    pub(crate) fn renew_models(&self) {
        self.primary.renew_model();
        for slot in &self.slots {
            if let State::Loaded(font, _) = &slot.state {
                font.renew_model();
            }
        }
    }

    /// Whether the font with this id is a fallback font that a panic retired.
    pub(crate) fn is_retired(&self, id: u32) -> bool {
        let slot = usize::try_from(id).ok().and_then(|i| self.slots.get(i));
        slot.is_some_and(Slot::is_retired)
    }

    /// The font with this id, if it is loaded and not retired. Every font that shaping picked
    /// stays loaded, unless a panic in a call into its model retires it.
    pub(crate) fn font(&self, id: u32) -> Option<&Font> {
        match &self.slots.get(usize::try_from(id).ok()?)?.state {
            State::Primary(_) => Some(&self.primary),
            State::Loaded(font, _) if !font.is_retired() => Some(font),
            _ => None,
        }
    }

    /// Splits `text` into runs of one font and one script each ([`TextRun`]), in text order
    /// and covering all of `text`.
    ///
    /// Each grapheme cluster goes to the first font that has a glyph for every character in it
    /// (default-ignorable characters such as ZWJ and variation selectors are not checked), so
    /// a cluster is never split between fonts. When no font has them all, the cluster goes to
    /// the first font that has its first character, and else to the primary font, which draws
    /// `.notdef`. A cluster the primary font lacks first tries the font of the text before it,
    /// so a long Japanese note asks the chain once, not once per character. White space and
    /// common punctuation stay in the run before them (at the start, the run after them) when
    /// that font has them, so "日本、 " is one run. Next to an emoji they go with the text
    /// instead (the text before the emoji, else the text after it), so the space in
    /// "Hi 😀 there" is the text font's; only between emoji with no text around do they stay
    /// in the emoji font.
    ///
    /// Each font run is then split where the script changes, by the rule of [`script`]: each
    /// grapheme cluster gets a script, and neighbouring clusters with the same font and script
    /// make one run.
    ///
    /// Text that follows other text in the same paragraph (a chunk of a long one, see
    /// `wrap::chunk_ends`) passes the `carry` that text left: itemised in one go, those would
    /// have been the fonts and the script before it. Returns the runs and the carry after
    /// `text`.
    pub(crate) fn itemise_after(&mut self, text: &str, carry: Carry) -> (Vec<TextRun>, Carry) {
        if text.is_empty() {
            return (Vec::new(), carry);
        }
        if self.slots.len() == 1 {
            let mut runs = Vec::new();
            let after = script::each_script_run(text, carry.script, |range, script| {
                runs.push(TextRun {
                    range,
                    font: 0,
                    script,
                });
            });
            let all = Carry {
                text: Some(0),
                any: Some(0),
                script: after,
            };
            return (runs, all);
        }
        let mut clusters: Vec<(usize, &str, Option<u32>)> = Vec::new();
        // The font of the last text (not neutral, not emoji) cluster so far.
        let mut last_text = carry.text;
        for (i, g) in text.grapheme_indices(true) {
            let picked = (!is_neutral(g)).then(|| self.font_for(g, last_text));
            if let Some(id) = picked
                && !self.is_emoji_font(id)
            {
                last_text = Some(id);
            }
            clusters.push((i, g, picked));
        }
        let first = clusters.iter().find_map(|c| c.2);
        // For each cluster, the font of the next text (not neutral, not emoji) cluster after it.
        let mut next_text = vec![None; clusters.len()];
        let mut after = None;
        for (n, c) in clusters.iter().enumerate().rev() {
            next_text[n] = after;
            if let Some(id) = c.2
                && !self.is_emoji_font(id)
            {
                after = Some(id);
            }
        }
        let mut prev: Option<u32> = carry.any;
        let mut prev_text: Option<u32> = carry.text;
        let mut scripts = script::ScriptResolver::new(text, carry.script);
        let mut runs: Vec<TextRun> = Vec::new();
        for (n, (i, g, picked)) in clusters.into_iter().enumerate() {
            let id = picked.unwrap_or_else(|| {
                let near = prev.or(first);
                let candidates = match near {
                    Some(e) if self.is_emoji_font(e) => [prev_text, next_text[n], near],
                    _ => [near, None, None],
                };
                candidates
                    .into_iter()
                    .flatten()
                    .find(|&p| self.coverage(p).is_some_and(|c| c.has_all(g)))
                    .unwrap_or_else(|| self.font_for(g, None))
            });
            if picked.is_some() && !self.is_emoji_font(id) {
                prev_text = Some(id);
            }
            prev = Some(id);
            push_run(&mut runs, i..i + g.len(), id, scripts.next(i, g));
        }
        let after = Carry {
            text: prev_text,
            any: prev,
            script: scripts.carry(),
        };
        (runs, after)
    }

    fn coverage(&self, id: u32) -> Option<&Coverage> {
        self.slots.get(usize::try_from(id).ok()?)?.coverage()
    }

    fn is_emoji_font(&self, id: u32) -> bool {
        usize::try_from(id)
            .ok()
            .and_then(|i| self.slots.get(i))
            .is_some_and(Slot::is_emoji)
    }

    /// The emoji family for an emoji cluster: the first that has all of it and can draw it in
    /// color, else the first that has it at all (its outlines then draw in one color).
    ///
    /// An emoji family read here and found outline-only (a `COLR` table that cannot be
    /// painted) is passed over while a later one may have color, and its bytes are let go
    /// again when one does. Android 13 and later list the COLRv1 Noto Color Emoji before any
    /// CBDT one; it has color, so it is the one used.
    fn emoji_font_for(&mut self, recent: &mut Option<(String, FontData)>, cluster: &str) -> Found {
        let loaded_before: Vec<bool> = self.slots.iter().map(Slot::is_loaded).collect();
        let mut passed: Vec<usize> = Vec::new();
        loop {
            let found =
                self.first_covering(recent, |s| s.is_emoji() && !s.outline_only, cluster, true);
            let Found::Font(id) = found else {
                if found == Found::Pending {
                    return Found::Pending;
                }
                break;
            };
            let i = id as usize;
            if !self.slots[i].outline_only {
                // Fonts read only for this lookup and passed over hold no glyph anyone uses.
                for p in passed {
                    if !loaded_before[p] {
                        self.slots[p].release();
                    }
                }
                return found;
            }
            passed.push(i);
        }
        self.first_covering(recent, Slot::is_emoji, cluster, false)
    }

    /// The font for one grapheme cluster, reading fallbacks as needed; `prev` is the font of
    /// the text cluster before it, if any. With a worker, a font still being read gives the
    /// primary font until it is read.
    ///
    /// Script hints come before the plain chain scan, so the first Japanese character does
    /// not read every Arabic, Hebrew, Thai ... font listed before the CJK families just to learn
    /// they lack it. Hinted families are still tried in chain order, so `prefer_lang` keeps
    /// choosing between the ja, zh and ko faces. An emoji cluster tries the emoji family even
    /// before the primary font (it asks for emoji presentation); the font before it and a
    /// script hint apply only when the primary font lacks the cluster.
    fn font_for(&mut self, cluster: &str, prev: Option<u32>) -> u32 {
        // The bytes of the file read last, so the faces of one .ttc are read once per lookup.
        let mut recent: Option<(String, FontData)> = None;
        let mut found = Found::None;
        if is_emoji_cluster(cluster) {
            found = self.emoji_font_for(&mut recent, cluster);
        }
        if found == Found::None && self.coverage(0).is_some_and(|c| c.has_all(cluster)) {
            return 0;
        }
        if found == Found::None
            && let Some(p) = prev.filter(|&p| p != 0)
            && self.font(p).is_some()
            && self.coverage(p).is_some_and(|c| c.has_all(cluster))
        {
            return p;
        }
        if found == Found::None
            && let Some(hint) = needed(cluster).next().and_then(script_hint)
        {
            found = self.first_covering(&mut recent, |s| s.fits(hint), cluster, false);
        }
        if found == Found::None {
            found = self.first_covering(&mut recent, |_| true, cluster, false);
        }
        if found == Found::None
            && let Some(ch) = needed(cluster).next()
        {
            let mut one = [0; 4];
            found = self.first_covering(&mut recent, |_| true, ch.encode_utf8(&mut one), false);
        }
        match found {
            Found::Font(id) => id,
            Found::None | Found::Pending => 0,
        }
    }

    /// The first font, in order among the slots `pick` accepts, that has every character of
    /// `need`; it is loaded on return. With a worker, [`Found::Pending`] when that depends on
    /// a file not read yet (the worker is then asked for it); `color` tells the worker that
    /// only a font that can draw in color counts (`pick` cannot know before the read).
    fn first_covering(
        &mut self,
        recent: &mut Option<(String, FontData)>,
        pick: impl Fn(&Slot) -> bool,
        need: &str,
        color: bool,
    ) -> Found {
        if matches!(self.source, Source::Worker(_)) {
            return self.first_covering_in_background(pick, need, color);
        }
        let test = |c: &Coverage| c.has_all(need);
        for i in 0..self.slots.len() {
            #[cfg(test)]
            {
                self.slot_checks += 1;
            }
            self.slots[i].forget_if_retired();
            if !pick(&self.slots[i]) {
                continue;
            }
            let fresh = matches!(self.slots[i].state, State::Unread);
            if fresh {
                self.read(i, recent);
            }
            let covers = self.slots[i].coverage().is_some_and(test);
            let slot = &mut self.slots[i];
            match (&slot.state, covers) {
                (State::Primary(_) | State::Loaded(..), true) => {
                    return u32::try_from(i).map_or(Found::None, Found::Font);
                }
                (State::Probed(_), true) => {
                    self.read(i, recent);
                    if matches!(self.slots[i].state, State::Loaded(..)) {
                        return u32::try_from(i).map_or(Found::None, Found::Font);
                    }
                }
                (State::Loaded(..), false) if fresh => {
                    // Read only to learn its coverage: keep that, drop the bytes.
                    if let State::Loaded(_, c) = std::mem::replace(&mut slot.state, State::Missing)
                    {
                        slot.state = State::Probed(c);
                    }
                }
                _ => {}
            }
        }
        Found::None
    }

    /// [`Self::first_covering`] with a worker: known coverage answers at once; the first
    /// unread slot sends the worker every unread slot from there up to the next one known to
    /// cover, in one scan, so a character no font has costs one round trip. For sensitive text
    /// the scan is that one slot alone.
    fn first_covering_in_background(
        &mut self,
        pick: impl Fn(&Slot) -> bool,
        need: &str,
        color: bool,
    ) -> Found {
        let covers = |s: &Slot| s.coverage().is_some_and(|c| c.has_all(need));
        for i in 0..self.slots.len() {
            #[cfg(test)]
            {
                self.slot_checks += 1;
            }
            self.slots[i].forget_if_retired();
            let slot = &self.slots[i];
            if !pick(slot) {
                continue;
            }
            match slot.state {
                State::Primary(_) | State::Loaded(..) if covers(slot) => {
                    return u32::try_from(i).map_or(Found::None, Found::Font);
                }
                State::Probed(_) if covers(slot) => {
                    // Known to have it: read its bytes.
                    self.ask(vec![i], "", false);
                    return Found::Pending;
                }
                State::Loading(_) if covers(slot) => return Found::Pending,
                State::Pending => return Found::Pending,
                State::Unread if self.sensitive => {
                    // Without the characters the worker cannot tell where to stop, so it gets
                    // one file at a time (with the file's other faces that come next in the
                    // chain, which cost no more reads) and this thread checks each coverage:
                    // the same files are read as for any other text, at a round trip each.
                    // The grouping follows the chain alone, never the text.
                    let mut batch = vec![i];
                    for (j, s) in self.slots.iter().enumerate().skip(i + 1) {
                        if !pick(s) {
                            continue;
                        }
                        if !matches!(s.state, State::Unread) || s.file != slot.file {
                            break;
                        }
                        batch.push(j);
                    }
                    self.ask(batch, need, color);
                    return Found::Pending;
                }
                State::Unread => {
                    let mut batch = Vec::new();
                    for (j, s) in self.slots.iter().enumerate().skip(i) {
                        if !pick(s) {
                            continue;
                        }
                        match s.state {
                            State::Unread => batch.push(j),
                            State::Pending => break,
                            _ if covers(s) => break,
                            _ => {}
                        }
                    }
                    self.ask(batch, need, color);
                    return Found::Pending;
                }
                _ => {}
            }
        }
        Found::None
    }

    /// Marks the layouts that follow as of sensitive text, or not.
    pub(crate) fn set_sensitive(&mut self, sensitive: bool) {
        self.sensitive = sensitive;
    }

    /// Sends the worker a scan of `slots` (see [`Scan`]) and marks them as waiting for it. For
    /// sensitive text the scan carries no characters and keeps nothing loaded: it only learns
    /// coverage, and a later lookup loads the font that has the cluster (an empty `need`
    /// with `keep`).
    fn ask(&mut self, slots: Vec<usize>, need: &str, color: bool) {
        let (need, keep) = if self.sensitive && !need.is_empty() {
            ("", false)
        } else {
            (need, true)
        };
        #[cfg(test)]
        self.asked.push(need.to_owned());
        let wanted: Vec<Wanted> = slots
            .iter()
            .map(|&i| Wanted {
                slot: i,
                file: self.slots[i].file.clone(),
                index: self.slots[i].index,
                name: self.slots[i].name.clone(),
                shared: self.loaded_bytes(&self.slots[i].file),
            })
            .collect();
        let Source::Worker(worker) = &self.source else {
            return;
        };
        let scan = Scan {
            slots: wanted,
            need: need.to_owned(),
            color,
            keep,
        };
        if worker.scans.send(scan).is_err() {
            // The worker is gone; the next poll finds out and gives up on it.
            return;
        }
        for i in slots {
            let slot = &mut self.slots[i];
            slot.state = match std::mem::replace(&mut slot.state, State::Missing) {
                State::Probed(c) => State::Loading(c),
                _ => State::Pending,
            };
        }
    }

    /// The bytes of `file` when a loaded slot (or the primary font) already holds them.
    fn loaded_bytes(&self, file: &str) -> Option<FontData> {
        self.slots.iter().find_map(|s| match &s.state {
            State::Loaded(font, _) if s.file == file => Some(font.shared_bytes().clone()),
            State::Primary(_) if s.file == file => Some(self.primary.shared_bytes().clone()),
            _ => None,
        })
    }

    /// Reads slot `i`'s file and leaves it `Loaded` or `Missing`. Bytes come from `recent`, or
    /// from a loaded face of the same file, before the loader is asked.
    fn read(&mut self, i: usize, recent: &mut Option<(String, FontData)>) {
        let (file, index) = (self.slots[i].file.clone(), self.slots[i].index);
        let name = self.slots[i].name.clone();
        // `recent` first: fetch takes `shared` first, and a recent copy is the same bytes.
        let shared = recent
            .as_ref()
            .filter(|(f, _)| *f == file)
            .map(|(_, b)| b.clone())
            .or_else(|| self.loaded_bytes(&file));
        let opened = match &mut self.source {
            Source::Inline(load) => fetch(load, recent, &file, shared),
            _ => shared,
        }
        .and_then(|bytes| open(bytes, index, name.as_deref()));
        self.slots[i].state = match opened {
            Some((font, coverage, outline_only)) => {
                self.slots[i].outline_only = outline_only;
                State::Loaded(font, coverage)
            }
            None => State::Missing,
        };
    }
}

/// The regular face of a family: upright and closest to weight 400 (the first such), else the
/// first font. Serif-only `fallbackFor` fonts are never picked.
fn regular(fonts: &[FontEntry]) -> Option<&FontEntry> {
    let usable = || fonts.iter().filter(|f| !f.fallback_for);
    usable()
        .filter(|f| !f.italic)
        .min_by_key(|f| (i32::from(f.weight) - 400).abs())
        .or_else(|| usable().next())
}

/// The language subtag of a locale tag ("ja" from "ja-JP" or "ja_JP"); none for "und" or "".
fn language(tag: &str) -> Option<&str> {
    let lang = tag.split(['-', '_']).next()?.trim();
    (!lang.is_empty() && !lang.eq_ignore_ascii_case("und")).then_some(lang)
}

/// The script subtag of a locale tag (four letters, such as "Hant").
fn script(tag: &str) -> Option<&str> {
    tag.split(['-', '_'])
        .skip(1)
        .find(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// What the system locale asks of the fallback order.
struct LocalePref<'a> {
    lang: &'a str,
    /// For Chinese only: "Hant" or "Hans".
    script: Option<&'static str>,
}

impl<'a> LocalePref<'a> {
    fn parse(tag: &'a str) -> Option<LocalePref<'a>> {
        let lang = language(tag)?;
        let script = lang.eq_ignore_ascii_case("zh").then(|| {
            let traditional = match script(tag) {
                Some(s) => s.eq_ignore_ascii_case("Hant"),
                None => tag
                    .split(['-', '_'])
                    .skip(1)
                    .any(|p| ["TW", "HK", "MO"].iter().any(|r| p.eq_ignore_ascii_case(r))),
            };
            if traditional { "Hant" } else { "Hans" }
        });
        Some(LocalePref { lang, script })
    }

    /// 0: the language (and, for Chinese, the script); 1: the language in another script;
    /// 2: anything else.
    fn rank(&self, langs: &[String]) -> u8 {
        let mut best = 2;
        for tag in langs {
            if !language(tag).is_some_and(|l| l.eq_ignore_ascii_case(self.lang)) {
                continue;
            }
            match self.script {
                Some(want) if !script(tag).is_some_and(|s| s.eq_ignore_ascii_case(want)) => {
                    best = 1;
                }
                _ => return 0,
            }
        }
        best
    }
}

/// Which families to try first for a character, by its script: a set of bits, one for CJK
/// and one per script subtag in [`SCRIPTS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hint(u16);

/// The script subtags (as in `und-Arab`) of the scripts with their own fallback families on
/// Android; bit `1 + i` of a [`Hint`] is `SCRIPTS[i]`.
const SCRIPTS: [&str; 9] = [
    "Grek", "Cyrl", "Armn", "Hebr", "Arab", "Deva", "Beng", "Thai", "Zsye",
];

impl Hint {
    /// Families whose `lang` is Japanese, Chinese or Korean.
    const CJK: Hint = Hint(1);
    const GREK: Hint = Hint::script(0);
    const CYRL: Hint = Hint::script(1);
    const ARMN: Hint = Hint::script(2);
    const HEBR: Hint = Hint::script(3);
    const ARAB: Hint = Hint::script(4);
    const DEVA: Hint = Hint::script(5);
    const BENG: Hint = Hint::script(6);
    const THAI: Hint = Hint::script(7);
    /// The emoji families (`und-Zsye`).
    const EMOJI: Hint = Hint::script(8);

    const fn script(i: usize) -> Hint {
        Hint(2 << i)
    }

    /// The hints a family's `lang` tags give: CJK for a ja, zh or ko language, and each known
    /// script subtag.
    fn of_langs(langs: &[String]) -> Hint {
        let mut bits = 0;
        for tag in langs {
            if language(tag)
                .is_some_and(|l| ["ja", "zh", "ko"].iter().any(|c| l.eq_ignore_ascii_case(c)))
            {
                bits |= Hint::CJK.0;
            }
            for part in tag.split(['-', '_']) {
                if let Some(i) = SCRIPTS.iter().position(|s| part.eq_ignore_ascii_case(s)) {
                    bits |= Hint::script(i).0;
                }
            }
        }
        Hint(bits)
    }
}

/// The script hint for a cluster's first character. Ranges only: the blocks of the scripts
/// that have their own fallback families on Android.
fn script_hint(c: char) -> Option<Hint> {
    let hint = match c {
        '\u{1100}'..='\u{11FF}'
        | '\u{2E80}'..='\u{2FDF}'
        | '\u{3000}'..='\u{33FF}'
        | '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{9FFF}'
        | '\u{A960}'..='\u{A97F}'
        | '\u{AC00}'..='\u{D7FF}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FE30}'..='\u{FE4F}'
        | '\u{FF00}'..='\u{FFEF}'
        | '\u{1B000}'..='\u{1B16F}'
        | '\u{20000}'..='\u{3FFFF}' => Hint::CJK,
        '\u{0370}'..='\u{03FF}' | '\u{1F00}'..='\u{1FFF}' => Hint::GREK,
        '\u{0400}'..='\u{052F}'
        | '\u{1C80}'..='\u{1C8F}'
        | '\u{2DE0}'..='\u{2DFF}'
        | '\u{A640}'..='\u{A69F}' => Hint::CYRL,
        '\u{0530}'..='\u{058F}' | '\u{FB13}'..='\u{FB17}' => Hint::ARMN,
        '\u{0590}'..='\u{05FF}' | '\u{FB1D}'..='\u{FB4F}' => Hint::HEBR,
        '\u{0600}'..='\u{06FF}'
        | '\u{0750}'..='\u{077F}'
        | '\u{0870}'..='\u{08FF}'
        | '\u{FB50}'..='\u{FDFF}'
        | '\u{FE70}'..='\u{FEFF}' => Hint::ARAB,
        '\u{0900}'..='\u{097F}' | '\u{A8E0}'..='\u{A8FF}' => Hint::DEVA,
        '\u{0980}'..='\u{09FF}' => Hint::BENG,
        '\u{0E00}'..='\u{0E7F}' => Hint::THAI,
        _ => return None,
    };
    Some(hint)
}

/// A cluster that asks for an emoji: it has an Emoji_Presentation character, a regional
/// indicator, VS16, a ZWJ or a skin-tone modifier. Text-presentation symbols (★, ♥, © without
/// VS16) are not emoji clusters and follow the chain.
pub(crate) fn is_emoji_cluster(cluster: &str) -> bool {
    cluster.chars().any(|c| {
        matches!(c, '\u{FE0F}' | '\u{20E3}' | '\u{200D}' | '\u{1F1E6}'..='\u{1F1FF}' | '\u{1F3FB}'..='\u{1F3FF}')
            || is_emoji_presentation(c)
    })
}

/// Unicode 16's Emoji_Presentation property, as ranges.
fn is_emoji_presentation(c: char) -> bool {
    matches!(c,
        '\u{231A}'..='\u{231B}' | '\u{23E9}'..='\u{23EC}' | '\u{23F0}' | '\u{23F3}'
        | '\u{25FD}'..='\u{25FE}' | '\u{2614}'..='\u{2615}' | '\u{2648}'..='\u{2653}'
        | '\u{267F}' | '\u{2693}' | '\u{26A1}' | '\u{26AA}'..='\u{26AB}'
        | '\u{26BD}'..='\u{26BE}' | '\u{26C4}'..='\u{26C5}' | '\u{26CE}' | '\u{26D4}'
        | '\u{26EA}' | '\u{26F2}'..='\u{26F3}' | '\u{26F5}' | '\u{26FA}' | '\u{26FD}'
        | '\u{2705}' | '\u{270A}'..='\u{270B}' | '\u{2728}' | '\u{274C}' | '\u{274E}'
        | '\u{2753}'..='\u{2755}' | '\u{2757}' | '\u{2795}'..='\u{2797}' | '\u{27B0}'
        | '\u{27BF}' | '\u{2B1B}'..='\u{2B1C}' | '\u{2B50}' | '\u{2B55}'
        | '\u{1F004}' | '\u{1F0CF}' | '\u{1F18E}' | '\u{1F191}'..='\u{1F19A}'
        | '\u{1F201}' | '\u{1F21A}' | '\u{1F22F}' | '\u{1F232}'..='\u{1F236}'
        | '\u{1F238}'..='\u{1F23A}' | '\u{1F250}'..='\u{1F251}'
        | '\u{1F300}'..='\u{1F320}' | '\u{1F32D}'..='\u{1F335}' | '\u{1F337}'..='\u{1F37C}'
        | '\u{1F37E}'..='\u{1F393}' | '\u{1F3A0}'..='\u{1F3CA}' | '\u{1F3CF}'..='\u{1F3D3}'
        | '\u{1F3E0}'..='\u{1F3F0}' | '\u{1F3F4}' | '\u{1F3F8}'..='\u{1F43E}' | '\u{1F440}'
        | '\u{1F442}'..='\u{1F4FC}' | '\u{1F4FF}'..='\u{1F53D}' | '\u{1F54B}'..='\u{1F54E}'
        | '\u{1F550}'..='\u{1F567}' | '\u{1F57A}' | '\u{1F595}'..='\u{1F596}' | '\u{1F5A4}'
        | '\u{1F5FB}'..='\u{1F64F}' | '\u{1F680}'..='\u{1F6C5}' | '\u{1F6CC}'
        | '\u{1F6D0}'..='\u{1F6D2}' | '\u{1F6D5}'..='\u{1F6D7}' | '\u{1F6DC}'..='\u{1F6DF}'
        | '\u{1F6EB}'..='\u{1F6EC}' | '\u{1F6F4}'..='\u{1F6FC}' | '\u{1F7E0}'..='\u{1F7EB}'
        | '\u{1F7F0}' | '\u{1F90C}'..='\u{1F93A}' | '\u{1F93C}'..='\u{1F945}'
        | '\u{1F947}'..='\u{1F9FF}' | '\u{1FA70}'..='\u{1FA7C}' | '\u{1FA80}'..='\u{1FA89}'
        | '\u{1FA8F}'..='\u{1FAC6}' | '\u{1FACE}'..='\u{1FADC}' | '\u{1FADF}'..='\u{1FAE9}'
        | '\u{1FAF0}'..='\u{1FAF8}')
}

/// The characters of `cluster` that need a glyph of their own.
fn needed(cluster: &str) -> impl Iterator<Item = char> + '_ {
    cluster.chars().filter(|&c| !is_default_ignorable(c))
}

/// Unicode's Default_Ignorable_Code_Point: joiners, variation selectors, bidi controls, tags
/// and the like. Shapers hide them, so a font need not have them.
fn is_default_ignorable(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
        | '\u{FFA0}' | '\u{FFF0}'..='\u{FFF8}' | '\u{1BCA0}'..='\u{1BCA3}'
        | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}')
}

/// White space and punctuation that every script uses, which should not start a font run of
/// their own (a space between Japanese words stays in the Japanese font).
pub(crate) fn is_neutral(cluster: &str) -> bool {
    needed(cluster).all(|c| {
        c.is_whitespace()
            || c.is_ascii_punctuation()
            || matches!(c, '\u{2000}'..='\u{206F}' | '\u{3000}'..='\u{3003}' | '\u{3008}'..='\u{3011}')
    })
}

#[cfg(test)]
mod tests;
