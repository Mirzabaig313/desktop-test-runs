//! The stepped fade of an overlay scroll bar: shown in full while the view scrolls, held while the
//! pointer is over it or drags its thumb, then gone in a few steps. The ticker sleeps through the
//! hold and between the steps, so it asks for a frame only at each step, and it stops at the last
//! one: a bar at rest asks for no frame.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{Signal, Ticker, signal, ticker};

/// How long the bar stays in full after the view last moved, or after the pointer left it, in ms
/// (proposed: about the Mac's overlay scroller).
pub(crate) const FADE_HOLD_MS: u32 = 800;

/// The levels of the fade: the bar shows in full at this level and is gone at 0.
pub(crate) const FADE_STEPS: u8 = 5;

/// The time between two levels of the fade, in ms: the fade lasts `FADE_STEPS × FADE_STEP_MS`.
pub(crate) const FADE_STEP_MS: u32 = 40;

/// The fade of one bar. Its level is a signal, so the bar's paint follows it.
pub(super) struct Fade {
    level: Signal<u8>,
    ticker: Ticker,
    hovered: Cell<bool>,
    dragged: Cell<bool>,
}

impl Fade {
    /// A fade at rest: the bar does not show.
    pub(super) fn new() -> Rc<Fade> {
        let level = signal(0_u8);
        let slot: Rc<Cell<Option<Ticker>>> = Rc::default();
        let own = Rc::clone(&slot);
        let ticker = ticker(move |_dt_ms| {
            let next = level.get_untracked().saturating_sub(1);
            level.set(next);
            match own.get() {
                Some(t) if next > 0 => {
                    t.sleep(FADE_STEP_MS as f32);
                    true
                }
                _ => false,
            }
        });
        slot.set(Some(ticker));
        Rc::new(Fade {
            level,
            ticker,
            hovered: Cell::new(false),
            dragged: Cell::new(false),
        })
    }

    /// How much of the bar shows, from 0 (gone) to 1. Tracked.
    pub(super) fn opacity(&self) -> f32 {
        f32::from(self.level.get()) / f32::from(FADE_STEPS)
    }

    /// Whether the bar shows at all. Tracked.
    pub(super) fn shows(&self) -> bool {
        self.level.get() > 0
    }

    /// The view moved: the bar shows in full, and the hold starts again unless the pointer holds
    /// it.
    pub(super) fn wake(&self) {
        if self.level.get_untracked() != FADE_STEPS {
            self.level.set(FADE_STEPS);
        }
        if self.hovered.get() || self.dragged.get() {
            self.ticker.stop();
        } else {
            self.ticker.start();
            self.ticker.sleep(FADE_HOLD_MS as f32);
        }
    }

    /// The pointer came over the bar (`true`) or left it. Over a bar that shows, it holds it; it
    /// does not bring back a bar that is gone.
    pub(super) fn hover(&self, inside: bool) {
        self.hovered.set(inside);
        self.held_changed();
    }

    /// A thumb drag started (`true`) or ended: it holds the bar.
    pub(super) fn drag(&self, dragging: bool) {
        self.dragged.set(dragging);
        self.held_changed();
    }

    fn held_changed(&self) {
        if self.level.get_untracked() > 0 {
            self.wake();
        }
    }
}
