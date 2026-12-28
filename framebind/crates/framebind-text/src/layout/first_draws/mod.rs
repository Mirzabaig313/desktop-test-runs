//! Limits how many new glyphs a frame draws. Glyphs are rasterised on the thread that draws, so a
//! page of new letters would hold a frame up. A frame starts new glyphs until their counted work
//! ([`crate::raster::work`]) reaches its budget. Lines that need more are left out whole, and the
//! painter asks for another frame.
//!
//! The frames end while the same text is drawn: of three in a row that ask for another, at least
//! one starts a glyph or an icon, which is then in the atlas or known to have no room until the
//! atlas is packed again ([`super::room`]).
//!
//! Only counts are kept here, no glyph and no text.

use crate::wrap::TextLayout;

/// Work a frame may spend on new glyphs: about 1.5 ms on an Apple M4, 4 ms on a phone.
pub(crate) const FRAME_GLYPH_WORK: u64 = 1_500_000;

/// The same for a frame in which all of the window's text is new, where one late frame is better
/// than a page that fills over many: about 8 ms on an Apple M4, 22 ms on a phone.
pub(crate) const WINDOW_GLYPH_WORK: u64 = 8_000_000;

/// Work for all texts that go first ([`FrameWork::goes_first`]) once that is spent: about 0.5 ms on
/// an Apple M4.
pub(crate) const TURN_GLYPH_WORK: u64 = 500_000;

/// Most glyphs of a text that goes first because it was on screen.
pub(crate) const MAX_LABEL_GLYPHS: usize = 64;

/// How many new glyphs a frame may draw (see
/// [`TextPainter::begin_frame`](crate::TextPainter::begin_frame)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum FirstDraws {
    /// All of them, however long that takes.
    #[default]
    All,
    /// For a frame in which all of the window's text is new (the first one, a new text size, a
    /// return from the background): about 8 ms of work on an Apple M4.
    Window,
    /// For any other frame: about 1.5 ms of work on an Apple M4.
    Frame,
}

/// What became of a text in the last frame that drew it. The caller keeps one beside each text and
/// passes it to [`TextPainter::draw_text_layout`](crate::TextPainter::draw_text_layout). It holds
/// nothing of the text.
#[derive(Clone, Copy, Debug, Default)]
pub struct TextTurn {
    /// The low bits of the frame's number. A frame 65,536 earlier passes for the last one, which
    /// only lets the text go first once.
    frame: u16,
    /// The text's place among those that waited in the frame, from 1, or 0. Combined with
    /// [`TextTurn::SHOWN`].
    place: u16,
}

impl TextTurn {
    /// The bit of `place` that says the text was on screen with no line left out.
    const SHOWN: u16 = 1 << 15;

    fn waited_in(self, frame: u64) -> u16 {
        if self.frame == frame as u16 {
            self.place & !Self::SHOWN
        } else {
            0
        }
    }

    fn was_shown_in(self, frame: u64) -> bool {
        self.frame == frame as u16 && self.place & Self::SHOWN != 0
    }
}

/// What new glyphs have cost the frame so far, and what it owes.
#[derive(Default)]
pub(super) struct FrameWork {
    draws: FirstDraws,
    /// Spent of the frame's budget.
    spent: u64,
    /// Spent of [`TURN_GLYPH_WORK`].
    turn_spent: u64,
    /// The glyph being drawn is paid from `turn_spent`.
    is_in_turn: bool,
    /// A line of this frame waits for a glyph.
    owes_line: bool,
    /// A line of the frame before waited.
    owed_lines: bool,
    /// A letter is drawn from another position, or missing from a line that is there, until a later
    /// frame draws it.
    owes_letter: bool,
    /// A glyph found no room, in the grey atlas and in the colour one.
    lacks_room: [bool; 2],
    /// A letter is drawn from another sub-pixel position because its own found no room.
    lacks_place: bool,
    /// The texts that wait in this frame, up to 32,767.
    waiting: u16,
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

    fn is_budget_spent(&self) -> bool {
        match self.draws {
            FirstDraws::All => false,
            FirstDraws::Window => self.spent >= WINDOW_GLYPH_WORK,
            FirstDraws::Frame => self.spent >= FRAME_GLYPH_WORK,
        }
    }

    /// Whether a text may start no other new glyph in this frame.
    pub(super) fn is_spent(&self, goes_first: bool) -> bool {
        self.is_budget_spent() && (!goes_first || self.turn_spent >= TURN_GLYPH_WORK)
    }

    /// Whether the text of `turn` may go on when the frame's budget is spent.
    pub(super) fn goes_first(&self, turn: &TextTurn, layout: &TextLayout, frame: u64) -> bool {
        if !self.is_bounded() {
            return false;
        }
        let before = frame.wrapping_sub(1);
        // The only one that waited has the frame's budget to itself.
        let was_last = self.waited > 1 && turn.waited_in(before) == self.waited;
        // `frame` counts too, because a scene can be built twice in a frame.
        let was_shown = turn.was_shown_in(before) || turn.was_shown_in(frame);
        was_last || (was_shown && is_label(layout))
    }

    /// Until [`Self::end_glyph`], work is paid from the budget that has something left.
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

    pub(super) fn owe_line(&mut self) {
        self.owes_line = true;
    }

    pub(super) fn owe_letter(&mut self) {
        self.owes_letter = true;
    }

    /// Notes a glyph or an icon that found no room in the colour atlas (`color`) or the grey one.
    pub(super) fn lack_room(&mut self, color: bool) {
        self.lacks_room[usize::from(color)] = true;
    }

    /// Notes a letter whose own sub-pixel position found no room.
    pub(super) fn lack_place(&mut self) {
        self.lacks_place = true;
    }

    pub(super) fn lacks_place(&self) -> bool {
        self.is_bounded() && self.lacks_place
    }

    pub(super) fn lacks_room(&self, color: bool) -> bool {
        self.is_bounded() && self.lacks_room[usize::from(color)]
    }

    /// Whether the frame before left lines out, and this one has a budget.
    pub(super) fn owed_lines(&self) -> bool {
        self.is_bounded() && self.owed_lines
    }

    /// Whether this frame left out something that the next one can draw.
    pub(super) fn owes(&self) -> bool {
        self.owes_line || self.owes_letter
    }

    /// Notes whether a text is on screen with no line left out, and whether it waits. A text drawn
    /// twice in a frame keeps its place.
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

    /// Forgets what is owed and who waits. What the frame spent stays spent.
    pub(super) fn forget_owed(&mut self) {
        *self = FrameWork {
            draws: self.draws,
            spent: self.spent,
            turn_spent: self.turn_spent,
            ..FrameWork::default()
        };
    }

    #[cfg(test)]
    pub(super) fn spent(&self) -> u64 {
        self.spent + self.turn_spent
    }
}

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
    /// Draws `glyphs` as one line, frame by frame, until none is owed, and panics when the frames
    /// do not end. A frame that owes has drawn a glyph, so a round takes at most one frame more
    /// than there are glyphs. A repack of either atlas can add a round.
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
