//! The fade of an overlay scroll bar: shown while the view scrolls, held under the pointer, then
//! gone in a few steps. The ticker sleeps between them, so a bar at rest asks for no frame.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{Signal, Ticker, signal, ticker};

/// How long the bar stays after the view last moved or the pointer left it. About as long as the
/// Mac's.
pub(crate) const FADE_HOLD_MS: u32 = 800;

/// The number of steps. At this level the bar shows in full, and at 0 it is gone.
pub(crate) const FADE_STEPS: u8 = 5;

/// The time between two steps.
pub(crate) const FADE_STEP_MS: u32 = 40;

/// The bar's paint follows the level.
pub(super) struct Fade {
    level: Signal<u8>,
    ticker: Ticker,
    hovered: Cell<bool>,
    dragged: Cell<bool>,
}

impl Fade {
    pub(super) fn new() -> Rc<Fade> {
        let level = signal(0_u8);
        let slot: Rc<Cell<Option<Ticker>>> = Rc::default();
        let own = Rc::clone(&slot);
        let ticker = ticker(move |_dt_ms| {
            let next = level.get_untracked().saturating_sub(1);
            level.set(next);
            match own.get() {
                Some(t) if next > 0 => {
                    t.sleep(FADE_STEP_MS);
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

    /// From 0 to 1. Tracked.
    pub(super) fn opacity(&self) -> f32 {
        f32::from(self.level.get()) / f32::from(FADE_STEPS)
    }

    /// Tracked.
    pub(super) fn shows(&self) -> bool {
        self.level.get() > 0
    }

    /// The view moved: shows the bar in full and restarts the wait, unless the pointer holds it.
    pub(super) fn wake(&self) {
        if self.level.get_untracked() != FADE_STEPS {
            self.level.set(FADE_STEPS);
        }
        if self.hovered.get() || self.dragged.get() {
            self.ticker.stop();
        } else {
            self.ticker.start();
            self.ticker.sleep(FADE_HOLD_MS);
        }
    }

    /// The pointer came over the bar or left it. It holds a bar that shows, but does not bring one
    /// back.
    pub(super) fn hover(&self, inside: bool) {
        self.hovered.set(inside);
        self.held_changed();
    }

    /// A drag of the thumb started or ended.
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
