//! The order of pickers on the main thread. A pick waits until the picker before it is gone, as a
//! picker shown over a closing one goes away with it or never shows.
//!
//! It looks again every [`LOOK_MS`], for at most [`MAX_CLOSING_WAIT_MS`], and never blocks the main
//! thread.

use std::cell::RefCell;
use std::rc::Rc;

use crate::outcome::PickAnswer;

/// The longest a pick waits for an earlier picker, or for an animation of the app's own, to leave
/// the screen. After it the pick answers `ErrorCode::Unreadable`. A picker that is told to close
/// while it opens waits as long for the end of that animation, and is then closed anyway.
pub(crate) const MAX_CLOSING_WAIT_MS: u32 = 2_000;

pub(crate) const LOOK_MS: u32 = 50;

/// Whether the window in use can show a picker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Place {
    #[default]
    Free,
    /// Something is on its way in or out there.
    Busy,
    /// The app has no window to show one on.
    None,
}

/// A pick on its way to the main thread. Dropping it unshown ends the pick.
pub(crate) struct Request {
    pub(crate) pick: u64,
    pub(crate) types: Vec<String>,
    pub(crate) answer: PickAnswer,
}

pub(crate) trait Stage: Clone + 'static {
    type Picker: 'static;
    type Weak: Clone;

    fn place(&self) -> Place;

    /// A picker for one file of `types`, not shown yet. `None` when the system makes none.
    fn make(&self, types: &[String]) -> Option<Self::Picker>;

    /// Shows the picker of `pick`. Its end goes to `answer`, and to [`Presenter::ended`].
    fn show(&self, picker: &Self::Picker, pick: u64, answer: PickAnswer);

    /// Whether the system did not show it, asked a turn of the main thread after `show`.
    fn is_refused(&self, picker: &Self::Picker) -> bool;

    fn settle(&self, picker: &Self::Picker);

    /// Whether the picker is still on its way in, where a close would be lost.
    fn is_opening(&self, picker: &Self::Picker) -> bool;

    /// Whether the picker is off the screen, its closing animation included.
    fn is_gone(&self, picker: &Self::Picker) -> bool;

    fn close(&self, picker: &Self::Picker);

    fn weak(picker: &Self::Picker) -> Self::Weak;

    fn load(weak: &Self::Weak) -> Option<Self::Picker>;

    /// Runs `work` on this thread after `millis`, never inside this call.
    fn later(&self, millis: u32, work: Box<dyn FnOnce()>);
}

struct Entry<W> {
    pick: u64,
    picker: W,
    /// Its end was told, or it was told to close. It is only waited for.
    is_closing: bool,
}

/// The pickers of one main thread. Clones share them.
#[derive(Clone)]
pub(crate) struct Presenter<S: Stage> {
    stage: S,
    /// The pickers not known to be gone, at most one per half. Never borrowed while the stage runs.
    shown: Rc<RefCell<Vec<Entry<S::Weak>>>>,
}

impl<S: Stage> Presenter<S> {
    pub(crate) fn new(stage: S) -> Presenter<S> {
        Presenter {
            stage,
            shown: Rc::default(),
        }
    }

    /// Shows the picker of `request` once nothing closes, unless its pick ended by then.
    pub(crate) fn present(&self, request: Request) {
        self.look(request, MAX_CLOSING_WAIT_MS / LOOK_MS);
    }

    fn look(&self, request: Request, looks_left: u32) {
        if !request.answer.is_wanted() {
            return;
        }
        let place = if self.is_closing() {
            Place::Busy
        } else {
            self.stage.place()
        };
        match place {
            Place::Free => self.show(request),
            Place::Busy if looks_left > 0 => {
                let presenter = self.clone();
                let work = move || presenter.look(request, looks_left - 1);
                self.stage.later(LOOK_MS, Box::new(work));
            }
            // Dropping the request ends its pick.
            Place::Busy | Place::None => {}
        }
    }

    fn show(&self, request: Request) {
        let Request {
            pick,
            types,
            answer,
        } = request;
        let Some(picker) = self.stage.make(&types) else {
            return;
        };
        let failure = answer.failure();
        self.shown.borrow_mut().push(Entry {
            pick,
            picker: S::weak(&picker),
            is_closing: false,
        });
        self.stage.show(&picker, pick, answer);
        // Checked a turn later, as the headers do not say that a refusal can be told at once. The
        // picker is held until then: released, it would tell its end as "closed".
        let presenter = self.clone();
        let check = move || {
            if presenter.stage.is_refused(&picker) {
                failure.failed();
                presenter.forget(pick);
            } else {
                presenter.stage.settle(&picker);
            }
        };
        self.stage.later(0, Box::new(check));
    }

    /// Closes the picker of `pick`, if it shows and its end was not told.
    pub(crate) fn dismiss(&self, pick: u64) {
        let picker = self.mark_closing(pick);
        if let Some(picker) = picker.as_ref().and_then(S::load) {
            self.close(picker, MAX_CLOSING_WAIT_MS / LOOK_MS);
        }
    }

    fn close(&self, picker: S::Picker, looks_left: u32) {
        if looks_left > 0 && self.stage.is_opening(&picker) {
            let presenter = self.clone();
            let work = move || presenter.close(picker, looks_left - 1);
            self.stage.later(LOOK_MS, Box::new(work));
        } else {
            self.stage.close(&picker);
        }
    }

    /// The system told the end of `pick`: its picker is on its way out.
    pub(crate) fn ended(&self, pick: u64) {
        self.mark_closing(pick);
    }

    /// Whether a picker is still on its way out. Forgets the ones that are gone.
    fn is_closing(&self) -> bool {
        let closing: Vec<(u64, S::Weak)> = self
            .shown
            .borrow()
            .iter()
            .filter(|entry| entry.is_closing)
            .map(|entry| (entry.pick, entry.picker.clone()))
            .collect();
        let mut is_closing = false;
        for (pick, picker) in closing {
            if S::load(&picker).is_none_or(|picker| self.stage.is_gone(&picker)) {
                self.forget(pick);
            } else {
                is_closing = true;
            }
        }
        is_closing
    }

    /// Returns the picker of `pick` if it was not closing yet.
    fn mark_closing(&self, pick: u64) -> Option<S::Weak> {
        let mut shown = self.shown.borrow_mut();
        let entry = shown
            .iter_mut()
            .find(|entry| entry.pick == pick && !entry.is_closing)?;
        entry.is_closing = true;
        Some(entry.picker.clone())
    }

    fn forget(&self, pick: u64) {
        self.shown.borrow_mut().retain(|entry| entry.pick != pick);
    }
}
