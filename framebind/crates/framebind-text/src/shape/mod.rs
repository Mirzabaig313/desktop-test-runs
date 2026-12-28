use std::fmt;
use std::sync::Arc;

use zeroize::Zeroize;

use crate::fallback::{Carry, FontCollection};
use crate::font::Font;
use crate::wrap::wipe_vec;

pub(crate) mod plans;

/// One shaped glyph.
///
/// `Debug` prints no field, because a glyph id maps back to the character it draws.
#[derive(Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ShapedGlyph {
    /// The glyph id in its font.
    pub id: u16,
    /// The pen x in px from the start of the run, with the glyph's own offset.
    pub x: f32,
    /// The pen y in px, growing downwards, with the glyph's own offset.
    pub y: f32,
    /// The font of the [`crate::FontCollection`] that `id` belongs to. 0 is the primary font.
    pub font: u32,
}

/// A glyph with the byte offset of the first character it covers and the pen x without the glyph's
/// own offset. `Debug` prints no field, as for [`ShapedGlyph`].
#[derive(Clone, Copy)]
pub(crate) struct RunGlyph {
    pub glyph: ShapedGlyph,
    pub cluster: usize,
    pub pen_x: f32,
}

impl fmt::Debug for ShapedGlyph {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShapedGlyph").finish_non_exhaustive()
    }
}

impl fmt::Debug for RunGlyph {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunGlyph").finish_non_exhaustive()
    }
}

pub(crate) struct Run {
    pub glyphs: Vec<RunGlyph>,
    /// Total horizontal advance.
    pub advance: f32,
}

/// What a wipe writes over shaped glyphs.
pub(crate) const ZERO_GLYPH: ShapedGlyph = ShapedGlyph {
    id: 0,
    x: 0.0,
    y: 0.0,
    font: 0,
};

pub(crate) const ZERO_RUN_GLYPH: RunGlyph = RunGlyph {
    glyph: ZERO_GLYPH,
    cluster: 0,
    pen_x: 0.0,
};

impl Run {
    /// Overwrites every glyph, up to the list's capacity, and the advance. All of it maps back to
    /// the text.
    pub(crate) fn wipe(&mut self) {
        wipe_vec(&mut self.glyphs, ZERO_RUN_GLYPH);
        self.advance = 0.0;
        zeroize::optimization_barrier(&self.advance);
        #[cfg(test)]
        crate::wrap::count_wipe(crate::wrap::Wiped::Run);
    }
}

/// The shaper's buffer, reused from run to run. The painter keeps one for plain text. A sensitive
/// layout has its own ([`Shaper::sensitive`]), so the kept buffer never holds a secret's glyphs.
///
/// No `Debug`, because it holds the last run's glyphs.
pub(crate) struct Shaper {
    buffer: harfrust::Buffer,
    /// The most items the buffer held since the last wipe, which is how many [`Shaper::wipe`]
    /// zeroes.
    high_water: usize,
    /// The buffer holds secret text. It is wiped before each run and on drop.
    sensitive: bool,
}

impl Shaper {
    pub(crate) fn new() -> Shaper {
        Shaper {
            buffer: harfrust::Buffer::new(),
            high_water: 0,
            sensitive: false,
        }
    }

    /// A shaper for one sensitive layout, wiped before every run and on drop.
    pub(crate) fn sensitive() -> Shaper {
        Shaper {
            buffer: harfrust::Buffer::new(),
            high_water: 0,
            sensitive: true,
        }
    }

    /// Zeroes the buffer. harfrust has no call for that, but `set_length` after `clear` fills both
    /// of its lists with default items in the blocks they own. Room that shaping used past
    /// `high_water` within one call is not reached, nor are harfrust's digest and glyph set.
    pub(crate) fn wipe(&mut self) {
        let buffer = &mut self.buffer;
        buffer.clear();
        wipe_context(buffer);
        // The length is below harfrust's bound, and a failed allocation aborts the process.
        let set = buffer.set_length(self.high_water);
        debug_assert!(set, "a length under the bound is always set");
        // The barrier takes the whole buffer, because `glyph_infos` does not show the positions.
        zeroize::optimization_barrier(&*buffer);
        #[cfg(test)]
        record_wiped_buffer(buffer);
        self.high_water = 0;
    }

    #[cfg(test)]
    pub(crate) fn glyph_ids(&self) -> Vec<u32> {
        self.buffer
            .glyph_infos()
            .iter()
            .map(|i| i.glyph_id)
            .collect()
    }
}

/// Wipes on drop, so that an unwind through the layout wipes too.
impl Drop for Shaper {
    fn drop(&mut self) {
        if self.sensitive {
            self.wipe();
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ShapeConfig {
    /// Pixels per em.
    pub px: f32,
    /// See [`crate::weight`].
    pub weight: u16,
    /// Forces left to right, which keeps clusters ascending. Line layout relies on that.
    pub ltr: bool,
    /// HarfBuzz's `BEGINNING_OF_TEXT`: a combining mark that starts the text is drawn on a dotted
    /// circle.
    pub starts_paragraph: bool,
    /// HarfBuzz's `END_OF_TEXT`. harfrust 0.16.2 does not read it.
    pub ends_paragraph: bool,
}

impl ShapeConfig {
    pub(crate) fn paragraph(px: f32, weight: u16, ltr: bool) -> ShapeConfig {
        ShapeConfig {
            px,
            weight,
            ltr,
            starts_paragraph: true,
            ends_paragraph: true,
        }
    }

    fn flags(self) -> harfrust::BufferFlags {
        let mut flags = harfrust::BufferFlags::empty();
        flags.set(
            harfrust::BufferFlags::BEGINNING_OF_TEXT,
            self.starts_paragraph,
        );
        flags.set(harfrust::BufferFlags::END_OF_TEXT, self.ends_paragraph);
        flags
    }
}

/// Items a sensitive run's buffer has room for beyond twice its characters.
const SENSITIVE_ROOM_SLACK: usize = 8;

/// Reserves room for a sensitive run and returns it, in items. With room up front, harfrust rarely
/// has to grow its lists while shaping, which would free blocks that hold the run without wiping
/// them.
fn reserve_room(buffer: &mut harfrust::Buffer, text: &str) -> usize {
    let room = text
        .chars()
        .count()
        .saturating_mul(2)
        .saturating_add(SENSITIVE_ROOM_SLACK);
    let reserved = buffer.reserve(room);
    debug_assert!(reserved, "a room under the bound is always made");
    #[cfg(test)]
    RESERVED_RUNS.with(|n| n.set(n.get() + 1));
    room
}

#[cfg(test)]
thread_local! {
    /// Runs on this thread that [`reserve_room`] gave room.
    static RESERVED_RUNS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reserved_runs() -> u64 {
    RESERVED_RUNS.with(std::cell::Cell::get)
}

/// Most characters of context on each side of a run (`CONTEXT_LENGTH` in harfrust 0.16.2).
pub(crate) const MAX_CONTEXT_CHARS: usize = 5;

/// The paragraph's text on each side of a chunk that is shaped on its own (see `wrap::chunk_ends`).
/// Empty for a whole paragraph.
#[derive(Clone, Copy, Default)]
pub(crate) struct Around<'a> {
    pub before: &'a str,
    pub after: &'a str,
}

/// The script of a run and the text around it. The shaper needs the text for Arabic joining, Indic
/// matras at a word start and dotted circles.
#[derive(Clone, Copy)]
struct RunContext<'a> {
    script: harfrust::Script,
    /// The text before and after the run: the shaped text's own, then the paragraph's beyond it.
    before: [&'a str; 2],
    after: [&'a str; 2],
}

impl RunContext<'_> {
    /// The shaper guesses the script from the run's first letter.
    const NONE: RunContext<'static> = RunContext {
        script: harfrust::Script::COMMON,
        before: ["", ""],
        after: ["", ""],
    };
}

/// Shapes `text` at `px` pixels per em and the regular weight with one font, as one run with the
/// script of its first letter. Characters the font lacks come back as glyph 0 (`.notdef`). An
/// unusable font yields no glyphs.
pub fn shape(font: &Font, text: &str, px: f32) -> Vec<ShapedGlyph> {
    let config = ShapeConfig::paragraph(px, crate::weight::REGULAR, false);
    shape_run(&mut Shaper::new(), font, 0, text, config)
        .glyphs
        .into_iter()
        .map(|g| g.glyph)
        .collect()
}

/// Shapes `text` with a font and a script per run ([`FontCollection::itemise_after`]) and joins the
/// runs in text order. Clusters are byte offsets into `text`. There is no kerning or ligature
/// across a font or script change.
pub(crate) fn shape_text(
    fonts: &mut FontCollection,
    shaper: &mut Shaper,
    text: &str,
    config: ShapeConfig,
) -> Run {
    shape_text_after(
        fonts,
        shaper,
        text,
        config,
        Carry::default(),
        Around::default(),
    )
    .0
}

/// [`shape_text`] for text that follows other text. `around` is the paragraph's text on each side
/// of it. Consecutive runs of one font are shaped as one group ([`shape_group`]).
pub(crate) fn shape_text_after(
    fonts: &mut FontCollection,
    shaper: &mut Shaper,
    text: &str,
    config: ShapeConfig,
    carry: Carry,
    around: Around<'_>,
) -> (Run, Carry) {
    let mut out = Run {
        glyphs: Vec::new(),
        advance: 0.0,
    };
    let (runs, after) = fonts.itemise_after(text, carry);
    let last = runs.len().saturating_sub(1);
    let mut first = 0;
    while first < runs.len() {
        let id = runs[first].font;
        let end = runs[first..]
            .iter()
            .position(|run| run.font != id)
            .map_or(runs.len(), |n| first + n);
        let group = first;
        let jobs = runs[first..end].iter().enumerate().map(move |(i, run)| {
            let k = group + i;
            RunJob {
                text: &text[run.range.clone()],
                start: run.range.start,
                context: RunContext {
                    script: run.script,
                    before: [&text[..run.range.start], around.before],
                    after: [&text[run.range.end..], around.after],
                },
                config: ShapeConfig {
                    starts_paragraph: config.starts_paragraph && k == 0,
                    ends_paragraph: config.ends_paragraph && k == last,
                    ..config
                },
            }
        });
        first = end;
        let Some(font) = fonts.font(id) else {
            // Itemising loads every font it picks, so only a font that an earlier group retired is
            // missing here.
            debug_assert!(fonts.is_retired(id), "itemise picked font {id}, not loaded");
            continue;
        };
        let was_retired = font.is_retired();
        shape_group(shaper, (font, id), config.weight, jobs, &mut out);
        if !was_retired && font.is_retired() {
            fonts.note_retired();
        }
    }
    (out, after)
}

/// Shapes `text` in one run with one font and stamps `font_id` on the glyphs. The run is empty for
/// an empty text, a retired font, a shaper error, and a panic, which retires the font.
pub(crate) fn shape_run(
    shaper: &mut Shaper,
    font: &Font,
    font_id: u32,
    text: &str,
    config: ShapeConfig,
) -> Run {
    shape_run_in_context(shaper, font, font_id, text, config, RunContext::NONE)
}

/// [`shape_run`] with a script and the text around the run.
fn shape_run_in_context(
    shaper: &mut Shaper,
    font: &Font,
    font_id: u32,
    text: &str,
    config: ShapeConfig,
    context: RunContext<'_>,
) -> Run {
    let mut out = Run {
        glyphs: Vec::new(),
        advance: 0.0,
    };
    let job = RunJob {
        text,
        start: 0,
        context,
        config,
    };
    let font = (font, font_id);
    shape_group(shaper, font, config.weight, std::iter::once(job), &mut out);
    out
}

/// One run for [`shape_group`]. `start` is where its text starts in the text that the group belongs
/// to.
struct RunJob<'a> {
    text: &'a str,
    start: usize,
    context: RunContext<'a>,
    config: ShapeConfig,
}

/// Shapes `jobs`, runs of one font, in one call into the font's model and appends their glyphs to
/// `out`. An empty run, a font with unusable units per em and a shaper error add nothing for their
/// run. A panic retires the font, and the whole group adds nothing. The context is wiped after the
/// call, so a panic does not leave it in the buffer.
fn shape_group<'a>(
    shaper: &mut Shaper,
    (font, font_id): (&Font, u32),
    weight: u16,
    jobs: impl Iterator<Item = RunJob<'a>>,
    out: &mut Run,
) {
    let (len, advance) = (out.glyphs.len(), out.advance);
    let kept = font.shape_plans();
    let shaped = font.call_at(weight, |model| {
        let Some(units) = crate::font::units_per_em(model) else {
            return;
        };
        let shaper_font = harfrust::ShaperFont::new(model);
        let mut plans = GroupPlans::default();
        for job in jobs.filter(|job| !job.text.is_empty()) {
            let shaping = (model, &shaper_font, kept, &mut plans);
            shape_in(shaper, shaping, (font_id, units), &job, out);
        }
    });
    wipe_context(&mut shaper.buffer);
    if shaped.is_none() {
        out.glyphs.truncate(len);
        out.advance = advance;
    }
}

/// The plans one group has used, by script and direction. A group's runs often alternate between a
/// few scripts, such as Han and kana, and this avoids the font's lookup, which builds a key each
/// time.
#[derive(Default)]
struct GroupPlans([Option<Arc<harfrust::ShapePlan>>; plans::MAX_SHAPE_PLANS]);

impl GroupPlans {
    /// The group's plan, else the font's kept one.
    fn get(
        &mut self,
        (model, kept): (&read_fonts::model::Font, &plans::ShapePlans),
        script: Option<harfrust::Script>,
        direction: harfrust::Direction,
    ) -> Arc<harfrust::ShapePlan> {
        let same = |plan: &Arc<harfrust::ShapePlan>| {
            plan.script() == script && plan.direction() == direction
        };
        if let Some(plan) = self.0.iter().flatten().find(|plan| same(plan)) {
            return Arc::clone(plan);
        }
        let plan = kept.get(model, script, direction);
        if let Some(free) = self.0.iter_mut().find(|slot| slot.is_none()) {
            *free = Some(Arc::clone(&plan));
        }
        plan
    }
}

/// The font's model at the group's weight, its shaper font, its kept plans and the group's.
type Shaping<'s, 'm> = (
    &'s read_fonts::model::Font,
    &'s harfrust::ShaperFont<'m, 'm>,
    &'s plans::ShapePlans,
    &'s mut GroupPlans,
);

/// Shapes `job` and appends its glyphs to `out`, in pixels. `units` is the units per em. A shaper
/// error appends nothing. The caller wipes the context.
fn shape_in(
    shaper: &mut Shaper,
    (model, shaper_font, kept, group): Shaping<'_, '_>,
    (font_id, units): (u32, u16),
    job: &RunJob<'_>,
    out: &mut Run,
) {
    let (config, context, text) = (job.config, job.context, job.text);
    let scale = config.px / f32::from(units);
    // harfrust frees the blocks of a list it grows, so nothing of the last run may be left in them.
    if shaper.sensitive {
        shaper.wipe();
    }
    let Shaper {
        buffer,
        high_water,
        sensitive,
    } = shaper;
    // `clear` keeps the flags, so everything a run needs is set again. It also resets a buffer that
    // a panic left mid-shaping.
    buffer.clear();
    if *sensitive {
        *high_water = (*high_water).max(reserve_room(buffer, text));
    }
    buffer.set_flags(config.flags());
    buffer.push_str(text);
    *high_water = (*high_water).max(buffer.len());
    set_context(buffer, &context);
    if context.script != harfrust::Script::COMMON {
        buffer.set_script(Some(context.script));
    }
    // Sets the direction from the script, and the script when it was not set.
    buffer.guess_segment_properties();
    if config.ltr {
        buffer.set_direction(harfrust::Direction::LeftToRight);
    }
    #[cfg(test)]
    if PANIC_IN_SHAPING.take() {
        panic!("the test seam panicked with the run's text in the buffer");
    }
    #[cfg(test)]
    record_run(buffer, text.len(), config);
    let plan = group.get((model, kept), buffer.script(), buffer.direction());
    let options = harfrust::ShapeOptions::new().plan(Some(&plan));
    let shaped = harfrust::shape(shaper_font, buffer, options);
    *high_water = (*high_water).max(buffer.len());
    if shaped.is_err() {
        return;
    }
    let (x0, start) = (out.advance, job.start);
    let mut pen = (0.0f32, 0.0f32);
    let infos = buffer.glyph_infos().iter().zip(buffer.glyph_positions());
    out.glyphs.extend(infos.map(|(info, pos)| {
        let g = RunGlyph {
            glyph: ShapedGlyph {
                // Glyph ids are 16-bit in every supported font format.
                id: u16::try_from(info.glyph_id).unwrap_or(0),
                x: x0 + pen.0 + pos.x_offset as f32 * scale,
                y: pen.1 - pos.y_offset as f32 * scale,
                font: font_id,
            },
            cluster: info.cluster as usize + start,
            pen_x: x0 + pen.0,
        };
        pen.0 += pos.x_advance as f32 * scale;
        pen.1 -= pos.y_advance as f32 * scale;
        g
    }));
    out.advance = x0 + pen.0;
}

/// Hands the shaper up to [`MAX_CONTEXT_CHARS`] characters on each side of the run. The copies on
/// the stack are wiped, because the text may be a secret.
fn set_context(buffer: &mut harfrust::Buffer, context: &RunContext<'_>) {
    let mut chars = [0u32; MAX_CONTEXT_CHARS];
    let [near, far] = context.before;
    // harfrust takes the text before in reverse order, nearest first.
    let n = fill(&mut chars, near.chars().rev().chain(far.chars().rev()));
    buffer.set_pre_context_codepoints(&chars[..n]);
    let [near, far] = context.after;
    let n = fill(&mut chars, near.chars().chain(far.chars()));
    buffer.set_post_context_codepoints(&chars[..n]);
    chars.zeroize();
}

/// Overwrites the buffer's context, then empties it. harfrust keeps the context in arrays inside
/// the buffer, which would stay on the freed stack.
fn wipe_context(buffer: &mut harfrust::Buffer) {
    let zeros = [0u32; MAX_CONTEXT_CHARS];
    buffer.set_pre_context_codepoints(&zeros);
    buffer.set_post_context_codepoints(&zeros);
    buffer.set_pre_context_codepoints(&[]);
    buffer.set_post_context_codepoints(&[]);
    zeroize::optimization_barrier(&*buffer);
}

/// Writes the first characters of `from` into `into` and returns how many.
fn fill(into: &mut [u32; MAX_CONTEXT_CHARS], from: impl Iterator<Item = char>) -> usize {
    let mut n = 0;
    for (slot, c) in into.iter_mut().zip(from) {
        *slot = u32::from(c);
        n += 1;
    }
    n
}

#[cfg(test)]
thread_local! {
    /// The script tag and text length of each run shaped on this thread.
    static RUN_SCRIPTS: std::cell::RefCell<Vec<(u32, usize)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Whether each run shaped on this thread started and ended its paragraph.
    static RUN_EDGES: std::cell::RefCell<Vec<(bool, bool)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static RUN_CONTEXTS: std::cell::RefCell<Vec<RunContextRecord>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
thread_local! {
    /// What each [`Shaper::wipe`] on this thread left in its buffer: the items, and how many are
    /// not zero.
    static WIPED_BUFFERS: std::cell::RefCell<Vec<(usize, usize)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn record_wiped_buffer(buffer: &harfrust::Buffer) {
    let infos = buffer.glyph_infos();
    let used = infos.iter().filter(|i| i.glyph_id != 0 || i.cluster != 0);
    let left = (infos.len(), used.count());
    WIPED_BUFFERS.with(|w| w.borrow_mut().push(left));
}

/// Returns and empties the record of wipes on this thread, as (items, items not zero).
#[cfg(test)]
pub(crate) fn take_wiped_buffers() -> Vec<(usize, usize)> {
    WIPED_BUFFERS.with(|w| std::mem::take(&mut *w.borrow_mut()))
}

#[cfg(test)]
thread_local! {
    static PLAN_BUILDS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn count_plan_build() {
    PLAN_BUILDS.with(|b| b.set(b.get() + 1));
}

#[cfg(test)]
pub(crate) fn plan_builds() -> u64 {
    PLAN_BUILDS.with(std::cell::Cell::get)
}

/// The code points before the run (nearest first), the run's length in bytes and the code points
/// after it.
#[cfg(test)]
pub(crate) type RunContextRecord = (Vec<u32>, usize, Vec<u32>);

#[cfg(test)]
thread_local! {
    /// Off in timing tests, because the records grow with each run.
    static RECORDING: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

#[cfg(test)]
pub(crate) fn record_runs(on: bool) {
    RECORDING.set(on);
}

/// Records a run that is ready to shape.
#[cfg(test)]
fn record_run(buffer: &harfrust::Buffer, len: usize, config: ShapeConfig) {
    if !RECORDING.get() {
        return;
    }
    let script = buffer.script().unwrap_or(harfrust::Script::UNKNOWN);
    record_run_script(script.tag(), len);
    RUN_EDGES.with(|e| {
        let edges = (config.starts_paragraph, config.ends_paragraph);
        e.borrow_mut().push(edges);
    });
    record_run_context(buffer, len);
}

#[cfg(test)]
fn record_run_context(buffer: &harfrust::Buffer, len: usize) {
    let before = buffer.pre_context_codepoints().to_vec();
    let after = buffer.post_context_codepoints().to_vec();
    RUN_CONTEXTS.with(|c| c.borrow_mut().push((before, len, after)));
}

#[cfg(test)]
pub(crate) fn take_run_contexts() -> Vec<RunContextRecord> {
    RUN_CONTEXTS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

#[cfg(test)]
thread_local! {
    static PANIC_IN_SHAPING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Makes the next run on this thread panic with its text in the buffer.
#[cfg(test)]
fn panic_in_next_shaping() {
    PANIC_IN_SHAPING.set(true);
}

#[cfg(test)]
fn take_run_edges() -> Vec<(bool, bool)> {
    RUN_EDGES.with(|e| std::mem::take(&mut *e.borrow_mut()))
}

#[cfg(test)]
fn record_run_script(tag: harfrust::Tag, len: usize) {
    let tag = u32::from_be_bytes(tag.to_be_bytes());
    RUN_SCRIPTS.with(|s| s.borrow_mut().push((tag, len)));
}

#[cfg(test)]
fn take_run_scripts() -> Vec<u32> {
    RUN_SCRIPTS
        .with(|s| std::mem::take(&mut *s.borrow_mut()))
        .into_iter()
        .map(|(tag, _)| tag)
        .collect()
}

/// Returns and empties the recorded scripts, one tag per byte of text, so that the result does not
/// depend on how the text was cut into runs.
#[cfg(test)]
pub(crate) fn take_byte_scripts() -> Vec<u32> {
    RUN_SCRIPTS
        .with(|s| std::mem::take(&mut *s.borrow_mut()))
        .into_iter()
        .flat_map(|(tag, len)| std::iter::repeat_n(tag, len))
        .collect()
}

#[cfg(test)]
mod tests;
