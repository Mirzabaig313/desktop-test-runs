use std::fmt;
use std::sync::Arc;

use zeroize::Zeroize;

use crate::fallback::{Carry, FontCollection};
use crate::font::Font;
use crate::wrap::wipe_vec;

pub(crate) mod plans;

/// One shaped glyph. `x`/`y` are the pen position in pixels relative to the
/// start of the run, y growing downwards, including the glyph's own offset.
///
/// Its `Debug` prints no field (`ShapedGlyph { .. }`): a glyph id maps back to the character it
/// draws, and the glyph cannot know whether that text was a secret.
#[derive(Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ShapedGlyph {
    /// The glyph id in its font.
    pub id: u16,
    /// The pen x, in pixels from the start of the run (see above).
    pub x: f32,
    /// The pen y, in pixels, y growing downwards (see above).
    pub y: f32,
    /// Which font of the [`crate::FontCollection`] the glyph id belongs to (0 is the primary font).
    pub font: u32,
}

/// One glyph of a [`Run`]: the glyph, the byte offset of the first source
/// character it covers, and the pen x before the glyph's own offset.
///
/// Its `Debug` prints no field, as [`ShapedGlyph`]'s does.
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

/// Shaped text with cluster information, used by line layout.
pub(crate) struct Run {
    pub glyphs: Vec<RunGlyph>,
    /// Total horizontal advance.
    pub advance: f32,
}

/// A glyph with every field 0, which a wipe writes over the glyphs of shaped text.
pub(crate) const ZERO_GLYPH: ShapedGlyph = ShapedGlyph {
    id: 0,
    x: 0.0,
    y: 0.0,
    font: 0,
};

/// [`ZERO_GLYPH`] with cluster and pen x 0.
pub(crate) const ZERO_RUN_GLYPH: RunGlyph = RunGlyph {
    glyph: ZERO_GLYPH,
    cluster: 0,
    pen_x: 0.0,
};

impl Run {
    /// Overwrites every field of every glyph (id, position, font, cluster, pen x), up to the
    /// list's capacity, and the advance: all of it maps back to the text that was shaped.
    /// Allocates nothing.
    pub(crate) fn wipe(&mut self) {
        wipe_vec(&mut self.glyphs, ZERO_RUN_GLYPH);
        self.advance = 0.0;
        zeroize::optimization_barrier(&self.advance);
        #[cfg(test)]
        crate::wrap::count_wipe(crate::wrap::Wiped::Run);
    }
}

/// The shaper's working buffer, kept from run to run so a layout does not allocate one per
/// run: each run clears it (keeping its room) and sets everything it reads. The text painter
/// keeps one for plain text; a sensitive layout shapes in one of its own ([`Shaper::sensitive`]),
/// wiped when it drops, so the kept buffer never holds a secret's glyphs.
///
/// No `Debug`: it holds the last run's glyphs.
pub(crate) struct Shaper {
    buffer: harfrust::Buffer,
    /// The most items the buffer held after the text of a run was pushed into it and after the
    /// run was shaped, since the last wipe: harfrust's lists are never longer than this over
    /// what a caller can see, and [`Shaper::wipe`] zeroes that many.
    high_water: usize,
    /// Whether the buffer holds a secret's text: it is wiped before each run reuses it and when
    /// it drops.
    sensitive: bool,
}

impl Shaper {
    /// A shaper with an empty buffer, for plain text.
    pub(crate) fn new() -> Shaper {
        Shaper {
            buffer: harfrust::Buffer::new(),
            high_water: 0,
            sensitive: false,
        }
    }

    /// A shaper for one sensitive layout: it wipes its buffer before every run and when it drops.
    pub(crate) fn sensitive() -> Shaper {
        Shaper {
            buffer: harfrust::Buffer::new(),
            high_water: 0,
            sensitive: true,
        }
    }

    /// Overwrites what the buffer's lists held with zeros. harfrust gives no call that writes
    /// over its lists, but `clear` empties both and `set_length` after it fills both with
    /// default items up to the length asked for, in the blocks they already own (read in
    /// harfrust 0.16.2's `buffer.rs`: `enlarge` resizes both lists), so the buffer is cleared,
    /// set to `high_water` items and left with that many zero items. Room that shaping used
    /// past that length inside one call is not observable through harfrust's API and is not
    /// reached, nor are its digest and glyph set (what the shaper writes to `pos` while it
    /// shapes is zeroed with the items up to `high_water`).
    pub(crate) fn wipe(&mut self) {
        let buffer = &mut self.buffer;
        buffer.clear();
        wipe_context(buffer);
        // After `clear` the length asked for is under harfrust's bound, so this cannot answer
        // `false`; a failed allocation aborts the process.
        let set = buffer.set_length(self.high_water);
        debug_assert!(set, "a length under the bound is always set");
        // The whole buffer is passed to the barrier, so the writes into `pos`, which
        // `glyph_infos` does not show, are kept too.
        zeroize::optimization_barrier(&*buffer);
        #[cfg(test)]
        record_wiped_buffer(buffer);
        self.high_water = 0;
    }

    /// The glyph ids the buffer holds from its last run.
    #[cfg(test)]
    pub(crate) fn glyph_ids(&self) -> Vec<u32> {
        self.buffer
            .glyph_infos()
            .iter()
            .map(|i| i.glyph_id)
            .collect()
    }
}

/// A sensitive shaper wipes itself when it drops, unwinding included: an unwind through the
/// layout skips any call made after it (rule 37).
impl Drop for Shaper {
    fn drop(&mut self) {
        if self.sensitive {
            self.wipe();
        }
    }
}

/// How a text is shaped: its size, weight and direction, and whether it starts or ends its
/// paragraph. The shaper gets them as HarfBuzz defines its `BEGINNING_OF_TEXT` and
/// `END_OF_TEXT` flags: with the first, a combining mark that starts a paragraph is drawn on a
/// dotted circle. harfrust 0.16.2 does not read the second; it is set for a shaper that does.
#[derive(Clone, Copy)]
pub(crate) struct ShapeConfig {
    /// Pixels per em.
    pub px: f32,
    /// The weight (see [`crate::weight`]).
    pub weight: u16,
    /// Force left to right, which keeps clusters ascending along the result; line layout
    /// relies on that.
    pub ltr: bool,
    /// The text starts its paragraph.
    pub starts_paragraph: bool,
    /// The text ends its paragraph.
    pub ends_paragraph: bool,
}

impl ShapeConfig {
    /// A whole paragraph at `px`, `weight` and, with `ltr`, forced left to right.
    pub(crate) fn paragraph(px: f32, weight: u16, ltr: bool) -> ShapeConfig {
        ShapeConfig {
            px,
            weight,
            ltr,
            starts_paragraph: true,
            ends_paragraph: true,
        }
    }

    /// The shaper's flags for this text.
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

/// Gives a sensitive run's buffer room for its text twice over and a little more, made in one
/// block of zeros after the wipe, so harfrust's own growth while it shapes (decomposition,
/// reordering) rarely frees a block that holds the run; the wipe zeroes all of it. Answers the
/// room, in items.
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
    /// How many runs on this thread were given room up front ([`reserve_room`]).
    static RESERVED_RUNS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The runs on this thread that were given room up front (test builds only).
#[cfg(test)]
pub(crate) fn reserved_runs() -> u64 {
    RESERVED_RUNS.with(std::cell::Cell::get)
}

/// The most characters on each side of a run that the shaper reads as context: harfrust
/// 0.16.2 keeps 5 (`CONTEXT_LENGTH`) and drops the rest.
pub(crate) const MAX_CONTEXT_CHARS: usize = 5;

/// The paragraph's text on each side of a text shaped on its own (a chunk of a long
/// paragraph, see `wrap::chunk_ends`); empty for a whole paragraph.
#[derive(Clone, Copy, Default)]
pub(crate) struct Around<'a> {
    pub before: &'a str,
    pub after: &'a str,
}

/// What a run is shaped with besides its text and [`ShapeConfig`]: its script, and the text of
/// its paragraph on each side of it, which the shaper reads as context (Arabic joining, an
/// Indic left matra at a word start, and no dotted circle after text).
#[derive(Clone, Copy)]
struct RunContext<'a> {
    /// [`harfrust::Script::COMMON`] leaves the shaper to guess, which finds no strong script.
    script: harfrust::Script,
    /// The text before the run, nearest first: the shaped text's own, then the paragraph's
    /// before that.
    before: [&'a str; 2],
    /// The text after the run, nearest first.
    after: [&'a str; 2],
}

impl RunContext<'_> {
    /// No script and no context: the shaper guesses the script from the run's first letter.
    const NONE: RunContext<'static> = RunContext {
        script: harfrust::Script::COMMON,
        before: ["", ""],
        after: ["", ""],
    };
}

/// Shapes `text` at `px` pixels per em and the regular weight with one font (no fallback; every
/// glyph has font id 0), as a paragraph in one run, whose script the shaper guesses from its
/// first letter (layout splits a paragraph by script; this does not). Characters the font
/// lacks come back as glyph 0 (`.notdef`). An unusable font yields no glyphs.
pub fn shape(font: &Font, text: &str, px: f32) -> Vec<ShapedGlyph> {
    let config = ShapeConfig::paragraph(px, crate::weight::REGULAR, false);
    shape_run(&mut Shaper::new(), font, 0, text, config)
        .glyphs
        .into_iter()
        .map(|g| g.glyph)
        .collect()
}

/// Shapes `text` with a font and a script per run: [`FontCollection::itemise_after`] picks the
/// fonts and the scripts, each run is shaped on its own at the same size and weight with its
/// script and the text around it as context, and the runs are joined in text order. Clusters
/// are byte offsets into `text`; with `ltr` they ascend along the result. There is no kerning
/// or ligature across a font or script change (the fonts do not know each other's glyphs).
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

/// [`shape_text`] of text that follows other text (see [`FontCollection::itemise_after`]), with
/// `around` the paragraph's text on each side of it. The first run starts the paragraph when
/// `config` says the text does, and the last run ends it when the text does. Consecutive runs
/// of one font are shaped as one group ([`shape_group`]).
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
            // Itemising loads every font it picks, so only a font that a panic in an earlier
            // group of this text retired is gone here; its runs draw nothing.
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

/// Like [`shape`] but keeps clusters and the total advance, and stamps `font_id` on the glyphs,
/// in `shaper`'s buffer. A face with a usable `wght` axis is shaped at its instance at
/// `config.weight` (see [`crate::weight`]); others ignore the weight. The run is empty for an
/// empty text, a retired font, a shaper error, and a panic, which retires the font.
pub(crate) fn shape_run(
    shaper: &mut Shaper,
    font: &Font,
    font_id: u32,
    text: &str,
    config: ShapeConfig,
) -> Run {
    shape_run_in_context(shaper, font, font_id, text, config, RunContext::NONE)
}

/// [`shape_run`] with the run's script and the text around it (see [`RunContext`]).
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

/// One run for [`shape_group`]: its text, where that text starts in the text whose glyphs the
/// group appends to, its context and how it is shaped.
struct RunJob<'a> {
    text: &'a str,
    start: usize,
    context: RunContext<'a>,
    config: ShapeConfig,
}

/// Shapes `jobs`, runs of one font at `weight`, in one call into the font's model with one
/// shaper font, and appends their glyphs to `out` in order: clusters moved by each run's
/// `start`, x positions by the advance before the run. The plans the group uses are looked up
/// in the font once each ([`GroupPlans`]). An empty run, a font with unusable units per em and
/// a shaper error add nothing for their run; a panic retires the font, and the group adds
/// nothing. The buffer's context is wiped after the call, outside the panic boundary, so a
/// panic does not leave it in the buffer.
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

/// The plans one group has used, by script and direction: within one call into the font the
/// model's location is fixed, so these two tell its plans apart. A group's runs alternate
/// between a few scripts (Han and kana), and this spares each run the font's lookup, which
/// builds a key from the model's feature variations. At most [`plans::MAX_SHAPE_PLANS`]; past
/// that a run asks the font each time.
#[derive(Default)]
struct GroupPlans([Option<Arc<harfrust::ShapePlan>>; plans::MAX_SHAPE_PLANS]);

impl GroupPlans {
    /// The plan for `script` and `direction`: the group's, else the font's kept one (`kept`).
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

/// What [`shape_in`] shapes with: the font's model at the group's weight, its shaper font, its
/// kept plans and the group's.
type Shaping<'s, 'm> = (
    &'s read_fonts::model::Font,
    &'s harfrust::ShaperFont<'m, 'm>,
    &'s plans::ShapePlans,
    &'s mut GroupPlans,
);

/// Shapes `job`'s text into `buffer` with its script and context and the plan for its script
/// and direction (see [`Shaping`]), then appends the glyphs to `out`, positions in pixels
/// (`units` per em), stamped `font_id`, clusters moved by the job's start and x by `out`'s
/// advance so far. A shaper error appends nothing. The context stays in the buffer: the
/// group wipes it.
fn shape_in(
    shaper: &mut Shaper,
    (model, shaper_font, kept, group): Shaping<'_, '_>,
    (font_id, units): (u32, u16),
    job: &RunJob<'_>,
    out: &mut Run,
) {
    let (config, context, text) = (job.config, job.context, job.text);
    let scale = config.px / f32::from(units);
    // A longer run makes harfrust grow its lists, which frees the blocks they had: a secret's
    // buffer holds nothing of the last run by then.
    if shaper.sensitive {
        shaper.wipe();
    }
    let Shaper {
        buffer,
        high_water,
        sensitive,
    } = shaper;
    // Everything a run sets is set again here: `clear` keeps the flags, and leaves a buffer
    // that a panic left mid-shaping usable.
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
    // Sets the direction from the script (and the script, when it was not set).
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
                // Glyph ids are u16 in every font format we load; anything else is .notdef.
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

/// Hands the shaper up to [`MAX_CONTEXT_CHARS`] characters on each side of the run. The copies
/// on the stack are wiped: the text may be a secret.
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

/// Overwrites the context the buffer holds, then empties it: harfrust keeps it in arrays inside
/// the buffer, which a sensitive layout's buffer would otherwise take onto the freed stack
/// still holding up to [`MAX_CONTEXT_CHARS`] characters of the secret on each side.
fn wipe_context(buffer: &mut harfrust::Buffer) {
    let zeros = [0u32; MAX_CONTEXT_CHARS];
    buffer.set_pre_context_codepoints(&zeros);
    buffer.set_post_context_codepoints(&zeros);
    buffer.set_pre_context_codepoints(&[]);
    buffer.set_post_context_codepoints(&[]);
    zeroize::optimization_barrier(&*buffer);
}

/// Writes the first characters of `from` into `into`, as many as fit; how many it wrote.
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
    /// The script tag and text length of each run [`shape_run`] shaped on this thread, in
    /// order, for the tests' script pins.
    static RUN_SCRIPTS: std::cell::RefCell<Vec<(u32, usize)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Whether each run [`shape_run`] shaped on this thread started and ended its paragraph, in
    /// order, for the tests of the paragraph flags.
    static RUN_EDGES: std::cell::RefCell<Vec<(bool, bool)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The context each run [`shape_run`] shaped on this thread was given, in order: the
    /// characters before it (nearest first), its text's length in bytes, the characters after
    /// it.
    static RUN_CONTEXTS: std::cell::RefCell<Vec<RunContextRecord>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
thread_local! {
    /// What each [`Shaper::wipe`] on this thread left in its buffer: the items it holds and how
    /// many of them are not zero, in order.
    static WIPED_BUFFERS: std::cell::RefCell<Vec<(usize, usize)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Notes what a wipe left in `buffer` (test builds only).
#[cfg(test)]
fn record_wiped_buffer(buffer: &harfrust::Buffer) {
    let infos = buffer.glyph_infos();
    let used = infos.iter().filter(|i| i.glyph_id != 0 || i.cluster != 0);
    let left = (infos.len(), used.count());
    WIPED_BUFFERS.with(|w| w.borrow_mut().push(left));
}

/// What the wipes of shaper buffers on this thread left since the last call, in order, as
/// (items, items not zero) (test builds only).
#[cfg(test)]
pub(crate) fn take_wiped_buffers() -> Vec<(usize, usize)> {
    WIPED_BUFFERS.with(|w| std::mem::take(&mut *w.borrow_mut()))
}

#[cfg(test)]
thread_local! {
    /// How many shape plans this thread built.
    static PLAN_BUILDS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Counts one shape plan built on this thread (test builds only).
#[cfg(test)]
pub(crate) fn count_plan_build() {
    PLAN_BUILDS.with(|b| b.set(b.get() + 1));
}

/// The shape plans built on this thread so far (test builds only).
#[cfg(test)]
pub(crate) fn plan_builds() -> u64 {
    PLAN_BUILDS.with(std::cell::Cell::get)
}

/// One entry of the test seam's record of run contexts: the code points before the run
/// (nearest first), the run's length in bytes, the code points after it.
#[cfg(test)]
pub(crate) type RunContextRecord = (Vec<u32>, usize, Vec<u32>);

#[cfg(test)]
thread_local! {
    /// Whether the test seams record each run shaped on this thread: a timing test turns them
    /// off, as they grow a list per run.
    static RECORDING: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Turns the recording of runs on this thread on or off (test builds only).
#[cfg(test)]
pub(crate) fn record_runs(on: bool) {
    RECORDING.set(on);
}

/// Notes a run of `len` bytes the buffer holds, ready to shape: its script, its paragraph
/// edges and its context (test builds only).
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

/// Notes the context a run of `len` bytes is shaped with (test builds only).
#[cfg(test)]
fn record_run_context(buffer: &harfrust::Buffer, len: usize) {
    let before = buffer.pre_context_codepoints().to_vec();
    let after = buffer.post_context_codepoints().to_vec();
    RUN_CONTEXTS.with(|c| c.borrow_mut().push((before, len, after)));
}

/// The contexts of the runs shaped on this thread since the last call, in order (test builds
/// only).
#[cfg(test)]
pub(crate) fn take_run_contexts() -> Vec<RunContextRecord> {
    RUN_CONTEXTS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

#[cfg(test)]
thread_local! {
    /// Whether the next run shaped on this thread panics once its text is in the buffer.
    static PANIC_IN_SHAPING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Makes the next run shaped on this thread panic with its text in the buffer, as a panic
/// inside the shaper leaves it (test builds only).
#[cfg(test)]
fn panic_in_next_shaping() {
    PANIC_IN_SHAPING.set(true);
}

/// The paragraph edges of the runs shaped on this thread since the last call, in order (test
/// builds only).
#[cfg(test)]
fn take_run_edges() -> Vec<(bool, bool)> {
    RUN_EDGES.with(|e| std::mem::take(&mut *e.borrow_mut()))
}

/// Notes the script a run of `len` bytes is shaped with (test builds only).
#[cfg(test)]
fn record_run_script(tag: harfrust::Tag, len: usize) {
    let tag = u32::from_be_bytes(tag.to_be_bytes());
    RUN_SCRIPTS.with(|s| s.borrow_mut().push((tag, len)));
}

/// The scripts of the runs shaped on this thread since the last call, in order (test builds
/// only).
#[cfg(test)]
fn take_run_scripts() -> Vec<u32> {
    RUN_SCRIPTS
        .with(|s| std::mem::take(&mut *s.borrow_mut()))
        .into_iter()
        .map(|(tag, _)| tag)
        .collect()
}

/// The script each byte of the text shaped on this thread since the last call was shaped
/// with, in shaping order, one tag per byte of each run (test builds only). Runs that cover a
/// text in order give its bytes in order, however the text was cut into runs.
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
