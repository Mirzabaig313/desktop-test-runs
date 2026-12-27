//! A callback of the app's that waits for its result: it runs once, in a delivery and never from
//! inside the app's own call, and not at all once the screen that gave it is gone.
//!
//! The calls to the platform half belong to the plugin, so that the end of a screen cancels no
//! `clear`. Their callbacks belong to the screen. `Channel::call` alone knows which scope that is
//! (inside a handler, the scope the handler was made in): it runs its own callback there. So an
//! [`Answer`] makes one call that the channel itself refuses ([`in_next_delivery`]), and from that
//! callback on it knows the scope.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::Scope;
use framebind_core::plugin::Channel;

use crate::error::NotificationError;

/// What a show, a schedule, a remove and a clear come to.
pub(crate) type Outcome = Result<(), NotificationError>;

type OnResult = Box<dyn FnOnce(Outcome)>;

/// A channel that sends nothing: one byte is over its limit, so each call is refused as too large
/// at the next delivery, with a platform half or without.
const REFUSING: Channel = Channel::plain("framebind.notifications.refusing").max_message(0);

/// Runs `f` in the next delivery, in the scope that a plugin call made here belongs to. Never, when
/// that scope ends first.
pub(crate) fn in_next_delivery(f: impl FnOnce() + 'static) {
    REFUSING.call(0, vec![0], move |_| f());
}

/// A callback and what it waits for.
pub(crate) struct Answer(Rc<RefCell<State>>);

enum State {
    /// The scope is not known.
    New(OnResult),
    /// The result came first.
    Told(OnResult, Outcome),
    /// The scope is known; the result is not. `None` is for a call made outside every scope: the
    /// callback then runs in the plugin's own root scope, and what it makes there lives as long as
    /// the app.
    Placed(OnResult, Option<Scope>),
    /// The callback ran or was dropped.
    Done,
}

impl Answer {
    /// The answer for `on_result`, which the app gave in the call that runs now.
    pub(crate) fn new(on_result: impl FnOnce(Outcome) + 'static) -> Answer {
        let state = Rc::new(RefCell::new(State::New(Box::new(on_result))));
        let answer = Answer(Rc::clone(&state));
        in_next_delivery(move || Answer(state).place());
        answer
    }

    /// Keeps the current scope, or runs the callback in it when its result is there.
    fn place(self) {
        let state = self.0.replace(State::Done);
        match state {
            State::New(on_result) => {
                *self.0.borrow_mut() = State::Placed(on_result, Scope::current());
            }
            State::Told(on_result, outcome) => on_result(outcome),
            State::Placed(..) | State::Done => {}
        }
    }

    /// Gives the callback its result. Runs in a delivery, with nothing borrowed: the callback is
    /// the app's code, and may call the plugin.
    pub(crate) fn tell(self, outcome: Outcome) {
        let state = self.0.replace(State::Done);
        match state {
            State::New(on_result) => *self.0.borrow_mut() = State::Told(on_result, outcome),
            State::Placed(on_result, None) => on_result(outcome),
            State::Placed(on_result, Some(scope)) if scope.is_alive() => {
                scope.run(|| on_result(outcome));
            }
            // The screen is gone.
            State::Placed(..) | State::Told(..) | State::Done => {}
        }
    }
}
