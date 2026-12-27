//! How many new glyphs a frame may draw. A glyph is rasterised on the thread that draws, the first
//! time it is seen, so a page of new letters would hold a frame up. A frame starts new glyphs until
//! the work counted for them ([`crate::raster::work`]: about a nanosecond a unit on an Apple M4)
//! reaches its budget; the lines that need more are left out of it, whole, and the painter asks
//! for another frame.
//!
//! When the frames stop, every glyph on screen is drawn but those the atlas has no room for:
//! a frame that leaves something out says so ([`FrameWork::owes`]), and so does one that lacks room
//! while the atlas holds glyphs it did not use, which a later frame evicts before it draws
//! ([`crate::atlas::GlyphAtlas::make_room`]). And they stop while the same text is drawn. Of three frames in a row that ask for another
//! at least one starts a glyph or an icon. That is then in the atlas, or known to have no room
//! until the atlas is packed again ([`super::room`]), which ends once all in it is in use. Only
//! counts are kept here, no glyph and no text.

use crate::wrap::TextLayout;

/// The work a frame may spend on new glyphs before it starts no more: about 1.5 ms on an Apple M4
/// and 4 ms on the test phone.
pub(crate) const FRAME_GLYPH_WORK: u64 = 1_500_000;

/// The same for a frame in which all of the window's text is new, where a page that fills over
/// many frames would be worse than one late frame: about 8 ms on an Apple M4 and 22 ms on the test
/// phone.
pub(crate) const WINDOW_GLYPH_WORK: u64 = 8_000_000;

/// What the texts that go first ([`FrameWork::goes_first`]) may spend together when that is spent:
/// about 0.5 ms on an Apple M4, 78 kanji of 51 px or 6 colour emoji.
pub(crate) const TURN_GLYPH_WORK: u64 = 500_000;

/// The most glyphs of a text that goes first because it was on screen: a label's, not a page's.
pub(crate) const MAX_LABEL_GLYPHS: usize = 64;

/// How many new glyphs a frame may draw (see
/// [`TextPainter::begin_frame`](crate::TextPainter::begin_frame)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum FirstDraws {
    /// All of them: every line is in the frame, however long that takes. What a painter does until
    /// it is told otherwise.
    #[default]
    All,
    /// For a frame in which all of the window's text is new (the first one, a new text size, a
    /// return from the background): about 8 ms of work on an Apple M4.
    Window,
    /// For any other frame: about 1.5 ms of work on an Apple M4.
    Frame,
}

/// What became of a text in the last frame that drew it, kept by the caller beside the text, one
/// for each, and given to
/// [`TextPainter::draw_text_layout`](crate::TextPainter::draw_text_layout) each time. It holds the
/// number of a frame and a count, nothing of the text, in 4 bytes.
#[derive(Clone, Copy, Debug, Default)]
pub struct TextTurn {
    /// The low bits of that frame's number. One of 65,536 frames before passes for the last,
    /// which lets the text go first once.
    frame: u16,
    /// Which of the texts that waited in the frame it was, counted from 1, or 0; and
    /// [`TextTurn::SHOWN`].
    place: u16,
}

impl TextTurn {
    /// The bit of `place` that says the text was on screen with no line left out.
    const SHOWN: u16 = 1 << 15;

    /// Its place among the texts that waited in the frame `frame`; 0 for none.
    fn waited_in(self, frame: u64) -> u16 {
        if self.frame == frame as u16 {
            self.place & !Self::SHOWN
        } else {
            0
        }
    }

    /// Whether it was on screen, whole, in the frame `frame`.
    fn was_shown_in(self, frame: u64) -> bool {
        self.frame == frame as u16 && self.place & Self::SHOWN != 0
    }
}

/// What new glyphs have cost the frame so far, and what it owes.
#[derive(Default)]
pub(super) struct FrameWork {
    draws: FirstDraws,
    /// What was spent of the frame's budget.
    spent: u64,
    /// What was spent of [`TURN_GLYPH_WORK`].
    turn_spent: u64,
    /// The glyph being drawn is paid from the second.
    is_in_turn: bool,
    /// A line drawn in this frame waits for a glyph.
    owes_line: bool,
    /// The same of the frame before.
    owed_lines: bool,
    /// A letter is drawn from another position, or missing from a line that is there, until a
    /// later frame draws it.
    owes_letter: bool,
    /// A glyph found no room: in the grey atlas, in the color one.
    lacks_room: [bool; 2],
    /// A letter whose own sub-pixel position found no room is drawn from another one.
    lacks_place: bool,
    /// The texts that wait in this frame, counted up to 32,767.
    waiting: u16,
    /// The same of the frame before.
    waited: u16,
    /// What was spent of each budget when the last glyph paid from it was started.
    #[cfg(any(test, fuzzing))]
    before_last: [u64; 2],
}

impl FrameWork {
    pub(super) fn begin(&mut self, draws: FirstDraws) {
        *self = FrameWork {
            draws,
            owed_lines: self.owes_line,
            waited: self.waiting,
            ..FrameWork::default()
        };
    }

    /// Whether a glyph may be left for a later frame.
    pub(super) fn is_bounded(&self) -> bool {
        self.draws != FirstDraws::All
    }

    /// Whether the frame's own budget is spent.
    fn is_budget_spent(&self) -> bool {
        match self.draws {
            FirstDraws::All => false,
            FirstDraws::Window => self.spent >= WINDOW_GLYPH_WORK,
            FirstDraws::Frame => self.spent >= FRAME_GLYPH_WORK,
        }
    }

    /// Whether a text that goes first, or another one, starts no other new glyph in this frame.
    pub(super) fn is_spent(&self, goes_first: bool) -> bool {
        self.is_budget_spent() && (!goes_first || self.turn_spent >= TURN_GLYPH_WORK)
    }

    /// Whether the text of `turn`, drawn as `layout` in the frame `frame`, may go on when the
    /// frame's budget is spent.
    pub(super) fn goes_first(&self, turn: &TextTurn, layout: &TextLayout, frame: u64) -> bool {
        if !self.is_bounded() {
            return false;
        }
        let before = frame.wrapping_sub(1);
        // The only one that waited has the frame's budget to itself.
        let was_last = self.waited > 1 && turn.waited_in(before) == self.waited;
        // In this frame too: its scene is built again.
        let was_shown = turn.was_shown_in(before) || turn.was_shown_in(frame);
        was_last || (was_shown && is_label(layout))
    }

    /// Notes that a new glyph is started, by a text that goes first or not: what is spent until
    /// [`Self::end_glyph`] is paid from the budget that has something left.
    pub(super) fn start_glyph(&mut self, goes_first: bool) {
        self.is_in_turn = goes_first && self.is_budget_spent();
        #[cfg(any(test, fuzzing))]
        if self.is_in_turn {
            self.before_last[1] = self.turn_spent;
        } else {
            self.before_last[0] = self.spent;
        }
    }

    pub(super) fn end_glyph(&mut self) {
        self.is_in_turn = false;
    }

    pub(super) fn spend(&mut self, units: u64) {
        let spent = if self.is_in_turn {
            &mut self.turn_spent
        } else {
            &mut self.spent
        };
        *spent = spent.saturating_add(units);
    }

    /// Notes a line that waits.
    pub(super) fn owe_line(&mut self) {
        self.owes_line = true;
    }

    /// Notes a letter that waits while its line is drawn.
    pub(super) fn owe_letter(&mut self) {
        self.owes_letter = true;
    }

    /// Notes a glyph or an icon that has no room in the color atlas (`color`) or the grey one.
    pub(super) fn lack_room(&mut self, color: bool) {
        self.lacks_room[usize::from(color)] = true;
    }

    /// Notes a letter that is drawn from another sub-pixel position, as there is no room for its
    /// own.
    pub(super) fn lack_place(&mut self) {
        self.lacks_place = true;
    }

    /// Whether there was one in this frame.
    pub(super) fn lacks_place(&self) -> bool {
        self.is_bounded() && self.lacks_place
    }

    /// Whether one had none in this frame, which has a budget.
    pub(super) fn lacks_room(&self, color: bool) -> bool {
        self.is_bounded() && self.lacks_room[usize::from(color)]
    }

    /// Whether the frame before left lines out, which this one has a budget for.
    pub(super) fn owed_lines(&self) -> bool {
        self.is_bounded() && self.owed_lines
    }

    /// Whether this frame left out something that the next one can draw.
    pub(super) fn owes(&self) -> bool {
        self.owes_line || self.owes_letter
    }

    /// Notes what became of a text in the frame `frame`: whether it is on screen with no line left
    /// out, and whether it waits for a glyph. A text drawn twice in a frame, as when its scene is
    /// built again, keeps its place.
    pub(super) fn note_text(
        &mut self,
        turn: Option<&mut TextTurn>,
        frame: u64,
        is_shown: bool,
        waits: bool,
    ) {
        let mut place = turn.as_ref().map_or(0, |turn| turn.waited_in(frame));
        if !waits {
            place = 0;
        } else if place == 0 {
            self.waiting = (self.waiting + 1).min(TextTurn::SHOWN - 1);
            place = self.waiting;
        }
        if let Some(turn) = turn {
            let shown = if is_shown { TextTurn::SHOWN } else { 0 };
            *turn = TextTurn {
                frame: frame as u16,
                place: place | shown,
            };
        }
    }

    /// Forgets what is owed and who waits; what the frame spent stays spent.
    pub(super) fn forget_owed(&mut self) {
        *self = FrameWork {
            draws: self.draws,
            spent: self.spent,
            turn_spent: self.turn_spent,
            ..FrameWork::default()
        };
    }

    /// The units spent in this frame.
    #[cfg(test)]
    pub(super) fn spent(&self) -> u64 {
        self.spent + self.turn_spent
    }
}

/// Whether `layout` has at most [`MAX_LABEL_GLYPHS`] glyphs.
fn is_label(layout: &TextLayout) -> bool {
    let mut left = MAX_LABEL_GLYPHS;
    layout.lines.iter().all(|line| {
        let fits = line.glyphs.len() <= left;
        left = left.saturating_sub(line.glyphs.len());
        fits
    })
}

#[cfg(fuzzing)]
impl crate::TextPainter {
    /// Draws `glyphs` as one line, in frames of a budget each until none is owed: each frame starts
    /// its last new glyph below the budget, and the frames end. A frame that owes has drawn one, so
    /// one round takes at most as many frames as glyphs, and one more. A glyph without room is tried
    /// again once its atlas was packed: a round more for the grey atlas and one for the colour atlas.
    /// The longest seen was 20 frames for 16 glyphs of 768 px (2026-12-27).
    pub(crate) fn draw_in_frames(&mut self, glyphs: &[crate::ShapedGlyph], px: f32, weight: u16) {
        let run = super::Run {
            px,
            weight,
            zoom: None,
            color: framebind_render::color::Rgba(0, 0, 0, 255),
            is_field: false,
            goes_first: false,
        };
        const ROUNDS: usize = 3;
        for _ in 0..ROUNDS * (glyphs.len() + 1) {
            let mut scene = framebind_render::scene::Scene::default();
            self.begin_frame(FirstDraws::Frame);
            self.push_glyphs(&mut scene, glyphs, (0.0, 0.0), run, None);
            assert!(self.frame_work.before_last[0] < FRAME_GLYPH_WORK);
            if !self.owes_glyphs() {
                return;
            }
        }
        panic!("the frames that draw new glyphs do not end");
    }
}

#[cfg(test)]
mod tests;
