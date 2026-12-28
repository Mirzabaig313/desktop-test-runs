//! The font fallback chain: the primary font, then fallback fonts tried in order.
//!
//! A fallback font is read when a character is in no font before it. Its coverage is kept from then
//! on. Its bytes are kept only when it covers the character, so a character that no font has costs
//! one read of each remaining file, once, and little memory.
//!
//! The reads happen on the thread that lays text out, unless [`FontCollection::read_in_background`]
//! moves them to a worker.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc;
use std::time::Duration;

use read_fonts::types::GlyphId;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroize;

use crate::font::{Font, FontData, TextError, be16, be32, find_postscript};
use crate::unwind::drop_panic_payload;

mod chain;
mod cmap;
mod script;

use cmap::Subtable;
use script::push_run;
pub(crate) use script::{Carry, TextRun, script_settled_from};

pub use chain::{ChainFont, FaceName};

/// Reads the file of a [`ChainFont`]. `None` when it is missing, unreadable or refused.
type FontLoader = Box<dyn FnMut(&str) -> Option<FontData> + Send>;

/// Sorted, disjoint, inclusive ranges of the code points a font maps to a real glyph.
struct Coverage(Vec<(u32, u32)>);

/// One past the last Unicode scalar value.
const CODE_SPACE: usize = 0x11_0000;

/// Most code points looked up in a format 0, 6 or 10 subtable. Formats 0 and 6 name at most 65,536.
const MAX_LOOKUPS: usize = 1 << 17;

impl Coverage {
    /// The code points that the shaper maps to a glyph other than `.notdef`, so that the fallback
    /// never picks a font that draws `.notdef`. A `DMAP` table's subtable comes before the
    /// `cmap`'s. Empty for a retired font.
    ///
    /// Coverage is smaller than what the shaper maps, never larger, in four cases: groups or
    /// segments that are not sorted and disjoint cover nothing, glyph ids above 0xFFFF do not
    /// count, a format 10 subtable covers only its first [`MAX_LOOKUPS`] code points, and
    /// harfrust's remapping of legacy Arabic symbol fonts is not followed.
    ///
    /// The work is bounded by the table's length. Formats 12 and 13 are read group by group,
    /// because one group of a hostile font can span four billion code points.
    fn of(font: &Font) -> Coverage {
        font.call(|model| {
            use read_fonts::TableProvider;
            let tables = model.tables();
            let mut bits = vec![0u64; CODE_SPACE / 64];
            if let Ok(cmap) = tables.cmap() {
                cmap::mark_chosen(&cmap, &mut bits);
            }
            // Separate bits, because the symbol rule reads back only its own table's.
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

    fn has_all(&self, cluster: &str) -> bool {
        needed(cluster).all(|c| self.has(c))
    }
}

impl crate::font::Detached for Coverage {}

/// Sets the bits of the code points that `sub`, at `offset` in the raw `cmap` table, maps to a real
/// glyph.
fn mark_subtable(raw: &[u8], offset: usize, sub: Subtable<'_>, bits: &mut [u64]) {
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

/// Sets the bits for the format 12 or 13 (`many_to_one`) subtable at `start`, clamped to Unicode
/// and to glyph ids 1..=0xFFFF. Sets none when the groups run past the table or are not sorted and
/// disjoint.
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
    // Lookups binary-search the groups, so in other groups they would not find what is read here.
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
            // Code point `lo + k` maps to `glyph + k`, which must be in 1..=0xFFFF.
            if glyph > MAX_GLYPH {
                continue;
            }
            (lo + u64::from(glyph == 0), hi.min(lo + (MAX_GLYPH - glyph)))
        };
        let hi = hi.min(LAST);
        // Both fit in `u32`, because `lo <= hi <= LAST`.
        if lo <= hi {
            set_bits(bits, lo as u32, hi as u32);
        }
    }
}

/// The (start, end) code points of the format 4 subtable at `start`. Empty when the arrays run past
/// the table or the segments are not sorted and disjoint, because lookups binary-search them.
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

/// Counts work done reading a `cmap`, in tests only.
fn cmap_work(n: u64) {
    #[cfg(test)]
    CMAP_WORK.with(|w| w.set(w.get() + n));
    #[cfg(not(test))]
    let _ = n;
}

#[cfg(test)]
thread_local! {
    static CMAP_WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn has_bit(bits: &[u64], c: u32) -> bool {
    bits[c as usize / 64] & (1 << (c % 64)) != 0
}

fn set_bits(bits: &mut [u64], lo: u32, hi: u32) {
    let (lo, hi) = (lo as usize, hi as usize);
    for (w, word) in bits.iter_mut().enumerate().take(hi / 64 + 1).skip(lo / 64) {
        let from = if w == lo / 64 { lo % 64 } else { 0 };
        let to = if w == hi / 64 { hi % 64 } else { 63 };
        *word |= (u64::MAX >> (63 - to)) & (u64::MAX << from);
    }
}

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
    /// The font itself is in [`FontCollection::primary`].
    Primary(Coverage),
    Unread,
    /// Asked of the worker and not answered yet.
    Pending,
    /// Missing or not a usable font. Never read again.
    Missing,
    /// Read for its coverage. The bytes were dropped because nothing needed them.
    Probed(Coverage),
    /// Probed, and being read again on the worker because a cluster needs it.
    Loading(Coverage),
    Loaded(Font, Coverage),
}

pub(crate) struct Slot {
    pub file: String,
    /// The face of `file`. Meaningless while `name` is set.
    pub index: u32,
    /// The PostScript name of the face, found in `file` when it is first read.
    name: Option<String>,
    /// From the family's `lang` tags. Computed once, because a lookup tests them for every
    /// character the primary font lacks.
    hints: Hint,
    state: State,
    /// Known from a read to have no colour glyphs that can be drawn. Such an emoji font is used
    /// only when no colour one has the emoji.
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

    /// `None` when it is not known, or the font is retired.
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

    fn is_retired(&self) -> bool {
        matches!(&self.state, State::Loaded(font, _) if font.is_retired())
    }

    /// Drops a retired font and its bytes. It is never read again. A retired primary font stays.
    fn forget_if_retired(&mut self) {
        if self.is_retired() {
            self.state = State::Missing;
        }
    }

    fn is_emoji(&self) -> bool {
        self.fits(Hint::EMOJI)
    }

    /// Drops a loaded font's bytes and keeps its coverage. A retired font's slot becomes missing.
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
    /// The worker is reading a font that comes earlier in the order.
    Pending,
}

enum Source {
    /// [`FontCollection::single`] has no fallbacks.
    None,
    /// On the thread that lays text out, when a lookup first needs the file.
    Inline(FontLoader),
    /// On a worker thread (see [`FontCollection::read_in_background`]).
    Worker(Worker),
}

struct Worker {
    scans: mpsc::Sender<Scan>,
    results: mpsc::Receiver<Vec<(usize, Outcome)>>,
}

/// Slots for the worker to read in order. The first that has every character of `need` (and draws
/// in colour, with `color`) is kept loaded, the ones before it as coverage only, and the ones after
/// it are not read. An empty `need` keeps the first readable slot. Without `keep`, every slot is
/// read for its coverage only.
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
    /// The file's bytes, when another face of the file is loaded.
    shared: Option<FontData>,
}

enum Outcome {
    /// The last field says whether the font is outline-only, here and in `Probed`.
    Loaded(Font, Coverage, bool),
    Probed(Coverage, bool),
    Missing,
    /// Not read, because a slot before it was the one.
    Skipped,
}

/// The bytes of `file`: `shared`, else the file read last, else from the loader. The file read last
/// is dropped before a load, so at most one large file is in memory.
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

/// Opens the face called `name`, or face `index`, and reads its coverage and whether it is
/// outline-only.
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

/// How long the worker keeps the last file while no scan comes. The next scan of a lookup often
/// needs the same file, which can be 32 MB.
const RECENT_HOLD: Duration = Duration::from_secs(2);

/// The worker thread. It answers scans until the collection is gone.
fn work(
    mut load: FontLoader,
    hold: Duration,
    scans: &mpsc::Receiver<Scan>,
    results: &mpsc::Sender<Vec<(usize, Outcome)>>,
    notify: &(dyn Fn() + Send),
) {
    let mut recent: Option<(String, FontData)> = None;
    loop {
        // With no file held, sleep until the next scan, so that an idle app does not wake this
        // thread.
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
        // Text the user wrote is not kept past its scan.
        scan.need.zeroize();
        // `recent` stays for the next scan. It holds font bytes, not user data.
        if results.send(out).is_err() {
            return;
        }
        notify();
    }
}

/// An ordered font list: the primary font, then the fallbacks. Each grapheme cluster goes to the
/// first font that has all of its characters.
pub struct FontCollection {
    primary: Font,
    /// A glyph's font id is its slot index. Slot 0 is the primary font.
    pub(crate) slots: Vec<Slot>,
    source: Source,
    /// Paragraphs shaped by line layout, and slots looked at by fallback lookups.
    #[cfg(test)]
    pub(crate) paragraphs_shaped: usize,
    #[cfg(test)]
    pub(crate) slot_checks: usize,
    /// The layout in progress is of sensitive text ([`crate::TextStyle::sensitive`]), so scans
    /// carry none of its characters.
    sensitive: bool,
    /// A font retired and no [`FontCollection::poll`] has reported it yet. Text laid out with it
    /// has to be laid out again.
    retired_unseen: bool,
    /// The `need` of every scan sent.
    #[cfg(test)]
    pub(crate) asked: Vec<String>,
}

impl FontCollection {
    /// One font and no fallback. Characters it lacks draw as `.notdef`.
    pub fn single(font: Font) -> Self {
        let coverage = Coverage::of(&font);
        let outline_only = !font.color_format().has_color();
        let primary = State::Primary(coverage);
        let slot = Slot::new("", &FaceName::Index(0), &[], primary, outline_only);
        FontCollection::of_slots(font, vec![slot], Source::None)
    }

    /// `slots` starts with the slot of `primary`.
    fn of_slots(primary: Font, slots: Vec<Slot>, source: Source) -> Self {
        FontCollection {
            primary,
            slots,
            source,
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

    /// Reads fallback fonts on a worker thread from now on, so that the UI thread never waits for a
    /// font file.
    ///
    /// A lookup that needs an unread file asks the worker for it and gives the cluster to the
    /// primary font meanwhile. The worker calls `notify` on its own thread after each answer. The
    /// host then calls [`FontCollection::poll`] (through [`crate::TextPainter::poll_fonts`]) on the
    /// UI thread, and lays every text out again when that returns true.
    ///
    /// The worker is sent the characters it must find a font for, but none of a
    /// [`TextStyle::sensitive`](crate::TextStyle::sensitive) text. A panic in the loader or in
    /// `notify` ends the worker, and the fonts it owed then count as missing.
    ///
    /// Does nothing for a [`FontCollection::single`], or when called twice.
    ///
    /// # Errors
    /// [`TextError::Io`] when the thread cannot be started. The loader is gone then, and text the
    /// primary font lacks draws as `.notdef`.
    pub fn read_in_background(
        &mut self,
        notify: impl Fn() + Send + 'static,
    ) -> Result<(), TextError> {
        self.read_in_background_holding(notify, RECENT_HOLD)
    }

    /// `hold` is how long the worker keeps the file it read last. Tests that count file reads pass
    /// a long one.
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
                // `load` and `notify` are the host's code. The payload of a panic is dropped here
                // and not left in the thread's result.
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

    /// Takes the worker's answers. Returns true when any arrived, or when a font retired since the
    /// last call. Lookups may then give other fonts, so every text should be laid out again.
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
                            // Retired between its read and now.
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
                    // The worker panicked. What is pending counts as missing, and nothing more is
                    // asked.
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

    /// Makes the next [`FontCollection::poll`] return true.
    pub(crate) fn note_retired(&mut self) {
        self.retired_unseen = true;
    }

    pub(crate) fn has_unseen_retirement(&self) -> bool {
        self.retired_unseen
    }

    /// Whether the worker still owes an answer.
    pub fn is_pending(&self) -> bool {
        self.slots
            .iter()
            .any(|s| matches!(s.state, State::Pending | State::Loading(_)))
    }

    pub(crate) fn primary(&self) -> &Font {
        &self.primary
    }

    /// Drops every font's shape plans, which tell what kinds of text it shaped.
    pub(crate) fn clear_shape_plans(&self) {
        self.primary.shape_plans().clear();
        for slot in &self.slots {
            if let State::Loaded(font, _) = &slot.state {
                font.shape_plans().clear();
            }
        }
    }

    /// See [`Font::renew_model`].
    pub(crate) fn renew_models(&self) {
        self.primary.renew_model();
        for slot in &self.slots {
            if let State::Loaded(font, _) = &slot.state {
                font.renew_model();
            }
        }
    }

    pub(crate) fn is_retired(&self, id: u32) -> bool {
        let slot = usize::try_from(id).ok().and_then(|i| self.slots.get(i));
        slot.is_some_and(Slot::is_retired)
    }

    /// The font with this id, if it is loaded and not retired. Fonts that shaping picked stay
    /// loaded.
    pub(crate) fn font(&self, id: u32) -> Option<&Font> {
        match &self.slots.get(usize::try_from(id).ok()?)?.state {
            State::Primary(_) => Some(&self.primary),
            State::Loaded(font, _) if !font.is_retired() => Some(font),
            _ => None,
        }
    }

    /// Splits `text` into runs of one font and one script each, in text order.
    ///
    /// A grapheme cluster goes to the first font that has all of its characters, ignoring
    /// default-ignorable ones, so it is never split between fonts. When no font has them all, it
    /// goes to the first font that has its first character, else to the primary font. A cluster the
    /// primary font lacks first tries the font of the text before it, so a long Japanese note asks
    /// the chain once.
    ///
    /// White space and common punctuation stay in the run before them (at the start, the run after
    /// them) when that font has them. Next to an emoji they go with the text around it.
    ///
    /// Font runs are then split by script, by the rule of [`script`]. `carry` is what the text
    /// before this one in the same paragraph left, and the returned carry is for the text after it.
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
        // The font of the last cluster that is neither neutral nor emoji.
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
        // For each cluster, the font of the next cluster that is neither neutral nor emoji.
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

    /// The emoji family for a cluster: the first that has it in colour, else the first that has it
    /// at all. An outline-only family that was read for this lookup is released again when a colour
    /// one is found.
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
                // Read only for this lookup and not used.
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

    /// The font for one grapheme cluster. `prev` is the font of the text cluster before it. While
    /// the worker still reads a font, the answer is the primary one.
    ///
    /// Script hints come before the plain scan of the chain, so the first Japanese character does
    /// not read every Arabic, Hebrew or Thai font listed before the CJK families. An emoji cluster
    /// tries the emoji families even before the primary font.
    fn font_for(&mut self, cluster: &str, prev: Option<u32>) -> u32 {
        // The file read last, so that the faces of one `.ttc` are read once per lookup.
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

    /// The first font, among the slots `pick` accepts, that has every character of `need`. It is
    /// loaded on return. With a worker the answer can be [`Found::Pending`]. `color` tells the
    /// worker that only a font that can draw in colour counts, which `pick` cannot know before the
    /// read.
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
                    // Read only to learn its coverage.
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

    /// [`Self::first_covering`] with a worker. The first unread slot sends every unread slot up to
    /// the next one known to cover in one scan, so a character no font has costs one round trip.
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
                    // Known to have it, so only its bytes are read.
                    self.ask(vec![i], "", false);
                    return Found::Pending;
                }
                State::Loading(_) if covers(slot) => return Found::Pending,
                State::Pending => return Found::Pending,
                State::Unread if self.sensitive => {
                    // Without the characters the worker cannot tell where to stop, so it gets one
                    // file at a time, with the file's next faces in the chain. The grouping depends
                    // on the chain, never on the text.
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

    pub(crate) fn set_sensitive(&mut self, sensitive: bool) {
        self.sensitive = sensitive;
    }

    /// Sends the worker a scan of `slots` and marks them as waiting. For sensitive text the scan
    /// carries no characters and only learns coverage. A later lookup loads the font that has the
    /// cluster.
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
            // The next poll finds that the worker is gone.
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

    /// The bytes of `file`, when a loaded font already holds them.
    fn loaded_bytes(&self, file: &str) -> Option<FontData> {
        self.slots.iter().find_map(|s| match &s.state {
            State::Loaded(font, _) if s.file == file => Some(font.shared_bytes().clone()),
            State::Primary(_) if s.file == file => Some(self.primary.shared_bytes().clone()),
            _ => None,
        })
    }

    /// Reads slot `i`'s file and leaves it `Loaded` or `Missing`.
    fn read(&mut self, i: usize, recent: &mut Option<(String, FontData)>) {
        let (file, index) = (self.slots[i].file.clone(), self.slots[i].index);
        let name = self.slots[i].name.clone();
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

/// The language subtag of a locale tag ("ja" from "ja-JP" or "ja_JP"). `None` for "und" and "".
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

struct LocalePref<'a> {
    lang: &'a str,
    /// "Hant" or "Hans", for Chinese only.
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

    /// 0 for the language (and, for Chinese, the script), 1 for the language in another script, 2
    /// for anything else.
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

/// The families to try first for a character: a bit for CJK and one for each of [`SCRIPTS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hint(u16);

/// The scripts with their own fallback families on Android. Bit `1 + i` of a [`Hint`] is
/// `SCRIPTS[i]`.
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

/// The hint for a cluster's first character, by the blocks of the scripts that have their own
/// fallback families on Android.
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

/// Whether a cluster asks for an emoji. Text-presentation symbols (★, ♥, © without VS16) do not.
pub(crate) fn is_emoji_cluster(cluster: &str) -> bool {
    cluster.chars().any(|c| {
        matches!(c, '\u{FE0F}' | '\u{20E3}' | '\u{200D}' | '\u{1F1E6}'..='\u{1F1FF}' | '\u{1F3FB}'..='\u{1F3FF}')
            || is_emoji_presentation(c)
    })
}

/// Unicode 16's Emoji_Presentation property.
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

/// Unicode's Default_Ignorable_Code_Point. Shapers hide these characters, so a font need not have
/// them.
fn is_default_ignorable(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
        | '\u{FFA0}' | '\u{FFF0}'..='\u{FFF8}' | '\u{1BCA0}'..='\u{1BCA3}'
        | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}')
}

/// White space and punctuation that every script uses, which should not start a font run of their
/// own.
pub(crate) fn is_neutral(cluster: &str) -> bool {
    needed(cluster).all(|c| {
        c.is_whitespace()
            || c.is_ascii_punctuation()
            || matches!(c, '\u{2000}'..='\u{206F}' | '\u{3000}'..='\u{3003}' | '\u{3008}'..='\u{3011}')
    })
}

#[cfg(test)]
mod tests;
