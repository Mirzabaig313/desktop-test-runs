//! The scenarios: what the app does by itself, as if a person had.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{Ticker, after, frame_time, ticker};

use crate::Scenario;
use crate::orders::{BARS, bar_percent};
use crate::state::State;

const NS_PER_MS: i64 = 1_000_000;

/// How long the app rests between its first frame and `begin`.
const REST_BEFORE_MS: u32 = 1_000;
const REST_AFTER_MS: u32 = 1_000;

/// How far the table moves in a step, in dp.
const SCROLL_STEP: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    FirstFrame,
    Begin,
    End,
}

impl Mark {
    pub fn name(self) -> &'static str {
        match self {
            Mark::FirstFrame => "first-frame",
            Mark::Begin => "begin",
            Mark::End => "end",
        }
    }
}

impl Scenario {
    /// How far its steps are apart, in ms, and how many there are.
    fn steps(self) -> (i64, i64) {
        match self {
            Scenario::Rest => (10_000, 1),
            Scenario::Scroll => (16, 625),
            Scenario::Sort | Scenario::Search => (250, 20),
            Scenario::Live => (100, 100),
        }
    }

    /// Does one step, counted from 0, through the state that the widgets write.
    fn act(self, step: i64, state: State) {
        let is_even = step % 2 == 0;
        match self {
            Scenario::Rest => {}
            Scenario::Scroll => state.offset.set(scroll_offset(step)),
            Scenario::Sort => state.by_amount.set(is_even),
            Scenario::Search => {
                let words = if is_even { "ada" } else { "" };
                state.query.update(|query| query.set_text(words));
            }
            Scenario::Live => {
                let cents = state
                    .orders
                    .with(|all| all.get(step as usize).map(|o| o.cents));
                state.totals.update(|totals| {
                    totals.orders += 1;
                    totals.revenue_cents += cents.unwrap_or(0);
                    totals.customers += 1;
                    totals.refunds += 1;
                });
                let next = BARS as u64 + step as u64;
                state
                    .bars
                    .update(|bars| bars[step as usize % BARS] = bar_percent(next));
            }
        }
    }
}

/// Down for the first half of the steps and up again for the second.
fn scroll_offset(step: i64) -> f32 {
    let (_, steps) = Scenario::Scroll.steps();
    SCROLL_STEP * (step + 1).min(steps - 1 - step) as f32
}

/// Reports the first frame, then plays `scenario` if there is one.
pub(crate) fn start(
    scenario: Option<Scenario>,
    state: State,
    on_mark: impl Fn(Mark) + 'static,
    quit: impl Fn() + 'static,
) {
    let on_mark: Rc<dyn Fn(Mark)> = Rc::new(on_mark);
    let quit: Rc<dyn Fn()> = Rc::new(quit);
    let is_first = Cell::new(true);
    ticker(move |_| {
        // A ticker runs before its frame is drawn, so the first frame is with the system when the
        // second one begins.
        if is_first.replace(false) {
            return true;
        }
        on_mark(Mark::FirstFrame);
        if let Some(scenario) = scenario {
            let (on_mark, quit) = (Rc::clone(&on_mark), Rc::clone(&quit));
            after(REST_BEFORE_MS, move || play(scenario, state, on_mark, quit));
        }
        false
    })
    .start();
}

fn play(scenario: Scenario, state: State, on_mark: Rc<dyn Fn(Mark)>, quit: Rc<dyn Fn()>) {
    on_mark(Mark::Begin);
    let (step_ms, steps) = scenario.steps();
    let step_ns = step_ms * NS_PER_MS;
    let start_ns = frame_time().get_untracked();
    let me: Rc<Cell<Option<Ticker>>> = Rc::default();
    let handle = Rc::clone(&me);
    let next = Cell::new(0);
    let player = ticker(move |_| {
        let now_ns = frame_time().get_untracked();
        while next.get() < steps && start_ns + next.get() * step_ns <= now_ns {
            scenario.act(next.replace(next.get() + 1), state);
            // A frame can be too long for one step of 16 ms. Any other late step gets the next
            // frame for itself, or two sorts would cost as much as one.
            if scenario != Scenario::Scroll {
                break;
            }
        }
        let next_ns = start_ns + next.get() * step_ns;
        if next.get() == steps && next_ns <= now_ns {
            on_mark(Mark::End);
            let quit = Rc::clone(&quit);
            after(REST_AFTER_MS, move || quit());
            return false;
        }
        if let Some(player) = handle.get() {
            player.sleep_until(next_ns);
        }
        true
    });
    me.set(Some(player));
    player.start();
}
