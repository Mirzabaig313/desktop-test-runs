//! The order of pickers on the main thread, over a stage whose clock the test turns: a pick shows
//! only once the picker before it is gone.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use framebind_plugin_file_picker::platform::ErrorCode;

use crate::outcome::{Outcome, OutcomeWait, PickAnswer, PickRefusal, new_pick};
use crate::presenter::{LOOK_MS, MAX_CLOSING_WAIT_MS, Place, Presenter, Request, Stage};

/// A picker the system shows until the test takes it away.
#[derive(Default)]
struct FakePicker {
    is_opening: Cell<bool>,
    is_shown: Cell<bool>,
    closes: Cell<u32>,
    answer: RefCell<Option<PickAnswer>>,
}

/// Let go with no end told, it tells "closed", as the system's pickers do.
impl Drop for FakePicker {
    fn drop(&mut self) {
        if let Some(answer) = self.answer.take() {
            answer.closed();
        }
    }
}

/// The milliseconds to wait, and the work after them.
type Later = (u32, Box<dyn FnOnce()>);

#[derive(Default)]
struct Screen {
    /// Every picker made, in order; the system's hold of each.
    pickers: RefCell<Vec<Rc<FakePicker>>>,
    later: RefCell<VecDeque<Later>>,
    place: Cell<Place>,
    refuses: Cell<bool>,
    settled: Cell<u32>,
}

#[derive(Clone, Default)]
struct FakeStage(Rc<Screen>);

impl Stage for FakeStage {
    type Picker = Rc<FakePicker>;
    type Weak = Weak<FakePicker>;

    fn place(&self) -> Place {
        self.0.place.get()
    }

    fn make(&self, _types: &[String]) -> Option<Rc<FakePicker>> {
        let picker = Rc::<FakePicker>::default();
        self.0.pickers.borrow_mut().push(Rc::clone(&picker));
        Some(picker)
    }

    fn show(&self, picker: &Rc<FakePicker>, _pick: u64, answer: PickAnswer) {
        picker.is_shown.set(!self.0.refuses.get());
        *picker.answer.borrow_mut() = Some(answer);
    }

    fn is_refused(&self, picker: &Rc<FakePicker>) -> bool {
        !picker.is_shown.get()
    }

    fn settle(&self, _picker: &Rc<FakePicker>) {
        self.0.settled.set(self.0.settled.get() + 1);
    }

    fn is_opening(&self, picker: &Rc<FakePicker>) -> bool {
        picker.is_opening.get()
    }

    fn is_gone(&self, picker: &Rc<FakePicker>) -> bool {
        !picker.is_shown.get()
    }

    fn close(&self, picker: &Rc<FakePicker>) {
        picker.closes.set(picker.closes.get() + 1);
    }

    fn weak(picker: &Rc<FakePicker>) -> Weak<FakePicker> {
        Rc::downgrade(picker)
    }

    fn load(weak: &Weak<FakePicker>) -> Option<Rc<FakePicker>> {
        weak.upgrade()
    }

    fn later(&self, millis: u32, work: Box<dyn FnOnce()>) {
        self.0.later.borrow_mut().push_back((millis, work));
    }
}

struct Rig {
    presenter: Presenter<FakeStage>,
    screen: FakeStage,
    picks: Cell<u64>,
}

impl Rig {
    fn new() -> Rig {
        let screen = FakeStage::default();
        Rig {
            presenter: Presenter::new(screen.clone()),
            screen,
            picks: Cell::new(0),
        }
    }

    /// Asks for the next pick's picker: its number, and what waits for its end.
    fn present(&self) -> (u64, OutcomeWait, PickRefusal) {
        let pick = self.picks.get() + 1;
        self.picks.set(pick);
        let (wait, answer, refusal) = new_pick();
        self.presenter.present(Request {
            pick,
            types: Vec::new(),
            answer,
        });
        (pick, wait, refusal)
    }

    fn made(&self) -> usize {
        self.screen.0.pickers.borrow().len()
    }

    fn picker(&self, index: usize) -> Rc<FakePicker> {
        Rc::clone(&self.screen.0.pickers.borrow()[index])
    }

    /// Runs the work queued so far, not what it queues; the time it waited, in milliseconds.
    fn turn(&self) -> u32 {
        let queued = self.screen.0.later.take();
        queued
            .into_iter()
            .map(|(millis, work)| {
                work();
                millis
            })
            .max()
            .unwrap_or(0)
    }
}

fn is_unreadable(wait: OutcomeWait) -> bool {
    matches!(wait.wait(), Outcome::Failed(ErrorCode::Unreadable))
}

#[test]
fn a_pick_waits_for_a_cancelled_one_to_close() {
    let rig = Rig::new();
    let (first, _wait, _) = rig.present();
    rig.picker(0).is_opening.set(true);
    rig.presenter.dismiss(first);
    let (_, _second, _) = rig.present();
    rig.turn();
    // The opening motion runs: nothing closes, and nothing shows over it.
    assert_eq!((rig.picker(0).closes.get(), rig.made()), (0, 1));
    rig.picker(0).is_opening.set(false);
    rig.turn();
    rig.turn();
    assert_eq!((rig.picker(0).closes.get(), rig.made()), (1, 1));
    rig.picker(0).is_shown.set(false);
    rig.turn();
    assert_eq!(rig.made(), 2, "the first picker is gone");
}

#[test]
fn a_pick_waits_for_an_answered_one_to_close() {
    let rig = Rig::new();
    let (first, _wait, _) = rig.present();
    rig.turn();
    rig.presenter.ended(first);
    let (_, _second, _) = rig.present();
    rig.turn();
    assert_eq!(rig.made(), 1, "the user's own close still moves");
    rig.presenter.dismiss(first);
    assert_eq!(
        rig.picker(0).closes.get(),
        0,
        "an ended picker is not closed"
    );
    rig.picker(0).is_shown.set(false);
    rig.turn();
    assert_eq!(rig.made(), 2);
}

#[test]
fn a_pick_waits_for_the_apps_own_motion() {
    let rig = Rig::new();
    rig.screen.0.place.set(Place::Busy);
    let (_, _wait, _) = rig.present();
    rig.turn();
    assert_eq!(rig.made(), 0);
    rig.screen.0.place.set(Place::Free);
    rig.turn();
    assert_eq!(rig.made(), 1);
}

#[test]
fn the_wait_for_a_close_has_a_bound() {
    let rig = Rig::new();
    let (first, _wait, _) = rig.present();
    rig.turn();
    rig.presenter.dismiss(first);
    let (_, second, _) = rig.present();
    let mut waited = 0;
    while !rig.screen.0.later.borrow().is_empty() {
        waited += rig.turn();
    }
    assert_eq!(waited, MAX_CLOSING_WAIT_MS);
    assert_eq!(rig.made(), 1, "nothing showed over it");
    assert!(is_unreadable(second));
}

#[test]
fn a_cancel_ends_the_wait_for_a_close() {
    let rig = Rig::new();
    let (first, _wait, _) = rig.present();
    rig.turn();
    rig.presenter.dismiss(first);
    let (pick, second, refusal) = rig.present();
    refusal.refuse();
    rig.presenter.dismiss(pick);
    refusal.end();
    // Before any turn.
    assert!(matches!(
        second.wait(),
        Outcome::Failed(ErrorCode::Cancelled)
    ));
    rig.picker(0).is_shown.set(false);
    assert_eq!(rig.turn(), LOOK_MS);
    assert_eq!((rig.made(), rig.turn()), (1, 0), "nothing is left to do");
}

#[test]
fn a_motion_with_no_end_is_still_closed() {
    let rig = Rig::new();
    let (first, _wait, _) = rig.present();
    rig.picker(0).is_opening.set(true);
    rig.presenter.dismiss(first);
    while !rig.screen.0.later.borrow().is_empty() {
        rig.turn();
    }
    assert_eq!(rig.picker(0).closes.get(), 1);
}

#[test]
fn a_refused_picker_is_found_a_turn_later() {
    let rig = Rig::new();
    rig.screen.0.refuses.set(true);
    let (pick, wait, _) = rig.present();
    // UIKit lets go of it at once.
    rig.screen.0.pickers.borrow_mut().clear();
    assert_eq!(rig.turn(), 0);
    assert!(is_unreadable(wait));
    assert_eq!(rig.screen.0.settled.get(), 0);
    rig.presenter.dismiss(pick);
    // One that something else still holds is not closed either: it never showed.
    let (pick, _wait, _) = rig.present();
    rig.turn();
    rig.presenter.dismiss(pick);
    assert_eq!(rig.picker(0).closes.get(), 0);
    rig.screen.0.pickers.borrow_mut().clear();
    rig.screen.0.refuses.set(false);
    let (_, _wait, _) = rig.present();
    assert_eq!(rig.made(), 1, "it holds back no later pick");
    rig.turn();
    assert_eq!(rig.screen.0.settled.get(), 1);
}

#[test]
fn no_window_is_unreadable() {
    let rig = Rig::new();
    rig.screen.0.place.set(Place::None);
    let (_, wait, _) = rig.present();
    assert!(is_unreadable(wait));
    assert_eq!(rig.made(), 0);
}
