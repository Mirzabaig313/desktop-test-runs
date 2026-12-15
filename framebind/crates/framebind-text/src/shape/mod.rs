use std::fmt;

use crate::fallback::{Carry, FontCollection};
use crate::font::Font;
use crate::wrap::wipe_vec;

/// One shaped glyph. `x`/`y` are the pen position in pixels relative to the
/// start of the run, y growing downwards, including the glyph's own offset.
///
/// Its `Debug` prints no field (`ShapedGlyph { .. }`): a glyph id maps back to the character it
/// draws, and the glyph cannot know whether that text was a secret.
#[derive(Clone, Copy, PartialEq)]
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
/// keeps one for plain text; a sensitive layout shapes in one of its own, dropped with it, so
/// the kept buffer never holds a secret's glyphs.
///
/// No `Debug`: it holds the last run's glyphs.
pub(crate) struct Shaper {
    buffer: harfrust::Buffer,
}

impl Shaper {
    /// A shaper with an empty buffer.
    pub(crate) fn new() -> Shaper {
        Shaper {
            buffer: harfrust::Buffer::new(),
        }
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

/// Shapes `text` at `px` pixels per em and the regular weight with one font (no fallback; every
/// glyph has font id 0), as a paragraph. Characters the font lacks come back as glyph 0
/// (`.notdef`). An unusable font yields no glyphs.
pub fn shape(font: &Font, text: &str, px: f32) -> Vec<ShapedGlyph> {
    let config = ShapeConfig::paragraph(px, crate::weight::REGULAR, false);
    shape_run(&mut Shaper::new(), font, 0, text, config)
        .glyphs
        .into_iter()
        .map(|g| g.glyph)
        .collect()
}

/// Shapes `text` with a font per run: [`FontCollection::itemise_after`] picks the fonts, each run is
/// shaped on its own at the same size and weight, and the runs are joined in text order.
/// Clusters are byte offsets into `text`; with `ltr` they ascend along the result. There is no
/// kerning or ligature across a font change (the fonts do not know each other's glyphs).
pub(crate) fn shape_text(
    fonts: &mut FontCollection,
    shaper: &mut Shaper,
    text: &str,
    config: ShapeConfig,
) -> Run {
    shape_text_after(fonts, shaper, text, config, Carry::default()).0
}

/// [`shape_text`] of text that follows other text (see [`FontCollection::itemise_after`]). The
/// first run starts the paragraph when `config` says the text does, and the last run ends it
/// when the text does.
pub(crate) fn shape_text_after(
    fonts: &mut FontCollection,
    shaper: &mut Shaper,
    text: &str,
    config: ShapeConfig,
    carry: Carry,
) -> (Run, Carry) {
    let mut out = Run {
        glyphs: Vec::new(),
        advance: 0.0,
    };
    let (runs, after) = fonts.itemise_after(text, carry);
    let last = runs.len().saturating_sub(1);
    for (k, (range, id)) in runs.into_iter().enumerate() {
        // Itemising loads every font it picks, so this holds; a release build skips the run
        // rather than drawing it in the wrong font.
        debug_assert!(
            fonts.font(id).is_some(),
            "itemise picked font {id}, not loaded"
        );
        let Some(font) = fonts.font(id) else {
            continue;
        };
        let run_config = ShapeConfig {
            starts_paragraph: config.starts_paragraph && k == 0,
            ends_paragraph: config.ends_paragraph && k == last,
            ..config
        };
        let was_retired = font.is_retired();
        let run = shape_run(shaper, font, id, &text[range.clone()], run_config);
        if !was_retired && font.is_retired() {
            fonts.note_retired();
        }
        let x0 = out.advance;
        out.glyphs.extend(run.glyphs.into_iter().map(|g| RunGlyph {
            glyph: ShapedGlyph {
                x: g.glyph.x + x0,
                ..g.glyph
            },
            cluster: g.cluster + range.start,
            pen_x: g.pen_x + x0,
        }));
        out.advance += run.advance;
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
    let empty = || Run {
        glyphs: Vec::new(),
        advance: 0.0,
    };
    if text.is_empty() {
        return empty();
    }
    let buffer = &mut shaper.buffer;
    font.call_at(config.weight, |model| {
        shape_in(buffer, model, text, font_id, config)
    })
    .flatten()
    .unwrap_or_else(empty)
}

/// Shapes `text` in `model` into `buffer`, then reads the glyphs out, positions in pixels;
/// `None` for a font with unusable units per em or when the shaper answers an error.
fn shape_in(
    buffer: &mut harfrust::Buffer,
    model: &read_fonts::model::Font,
    text: &str,
    font_id: u32,
    config: ShapeConfig,
) -> Option<Run> {
    let scale = config.px / f32::from(crate::font::units_per_em(model)?);
    // Everything a run sets is set again here: `clear` keeps the flags, and leaves a buffer
    // that a panic left mid-shaping usable.
    buffer.clear();
    buffer.set_flags(config.flags());
    buffer.push_str(text);
    buffer.guess_segment_properties();
    if config.ltr {
        buffer.set_direction(harfrust::Direction::LeftToRight);
    }
    #[cfg(test)]
    if PANIC_IN_SHAPING.take() {
        panic!("the test seam panicked with the run's text in the buffer");
    }
    #[cfg(test)]
    {
        record_run_script(buffer.script().unwrap_or(harfrust::Script::UNKNOWN).tag());
        RUN_EDGES.with(|e| {
            let edges = (config.starts_paragraph, config.ends_paragraph);
            e.borrow_mut().push(edges);
        });
    }
    let shaper_font = harfrust::ShaperFont::new(model);
    harfrust::shape(&shaper_font, buffer, harfrust::ShapeOptions::new()).ok()?;
    let mut pen = (0.0f32, 0.0f32);
    let glyphs = buffer
        .glyph_infos()
        .iter()
        .zip(buffer.glyph_positions())
        .map(|(info, pos)| {
            let g = RunGlyph {
                glyph: ShapedGlyph {
                    // Glyph ids are u16 in every font format we load; anything else is .notdef.
                    id: u16::try_from(info.glyph_id).unwrap_or(0),
                    x: pen.0 + pos.x_offset as f32 * scale,
                    y: pen.1 - pos.y_offset as f32 * scale,
                    font: font_id,
                },
                cluster: info.cluster as usize,
                pen_x: pen.0,
            };
            pen.0 += pos.x_advance as f32 * scale;
            pen.1 -= pos.y_advance as f32 * scale;
            g
        })
        .collect();
    Some(Run {
        glyphs,
        advance: pen.0,
    })
}

#[cfg(test)]
thread_local! {
    /// The script tag of each run [`shape_run`] shaped on this thread, in order, for the tests'
    /// script pins.
    static RUN_SCRIPTS: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Whether each run [`shape_run`] shaped on this thread started and ended its paragraph, in
    /// order, for the tests of the paragraph flags.
    static RUN_EDGES: std::cell::RefCell<Vec<(bool, bool)>> =
        const { std::cell::RefCell::new(Vec::new()) };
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

/// Notes the script a run is shaped with (test builds only).
#[cfg(test)]
fn record_run_script(tag: harfrust::Tag) {
    let tag = u32::from_be_bytes(tag.to_be_bytes());
    RUN_SCRIPTS.with(|s| s.borrow_mut().push(tag));
}

/// The scripts of the runs shaped on this thread since the last call, in order (test builds
/// only).
#[cfg(test)]
fn take_run_scripts() -> Vec<u32> {
    RUN_SCRIPTS.with(|s| std::mem::take(&mut *s.borrow_mut()))
}

#[cfg(test)]
mod tests;
