//! `unlock`: it waits for the user on a thread of its own while other calls run, one at a time,
//! until the user, a cancel or the close ends it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf};

use super::fake::{Entry, OnUnlock};
use super::{
    ANY, FakeKeeper, HARDWARE, KEEPER_GUARD, NAME, Rig, call_by_hand, done, found, get, next, put,
    refused, rig, unlock,
};
use crate::platform::ErrorCode;
use crate::platform::testing::Bench;

const UNLOCK: &str = "framebind-store-unlock";

/// What a prompt that was shown is told.
enum Word {
    User(Result<(), ErrorCode>),
    Dismiss,
}

/// The test's end of one prompt.
pub(super) struct Prompt {
    word: Sender<Word>,
    thread: Option<String>,
}

impl Prompt {
    pub(super) fn ends(&self, answer: Result<(), ErrorCode>) {
        self.word
            .send(Word::User(answer))
            .expect("the prompt waits");
    }
}

/// An `unlock` that shows a prompt, whose test end goes to `shown_to`, and waits for the user or
/// for its cancel's hook. A dismissed one is `Refused`.
pub(super) fn waiting(shown_to: Sender<Prompt>) -> OnUnlock {
    let shown_to = Mutex::new(shown_to);
    Box::new(move |cancel| {
        let (word, words) = mpsc::channel();
        let dismiss = word.clone();
        cancel.on_cancel(move || {
            let _ = dismiss.send(Word::Dismiss);
        });
        let thread = thread::current().name().map(str::to_owned);
        let _ = shown_to
            .lock()
            .expect("no panic holds it")
            .send(Prompt { word, thread });
        match words.recv_timeout(KEEPER_GUARD) {
            Ok(Word::User(answer)) => answer,
            Ok(Word::Dismiss) => Err(ErrorCode::Refused),
            Err(_) => Err(ErrorCode::Unavailable),
        }
    })
}

fn prompting() -> (Rig, Receiver<Prompt>) {
    let (shown_to, shown) = mpsc::channel();
    let mut keeper = FakeKeeper::good().holding(NAME, Entry::basic(b"old"));
    keeper.on_unlock = waiting(shown_to);
    (rig(keeper), shown)
}

#[test]
fn the_users_answer_is_the_calls() {
    let (rig, shown) = prompting();
    for (user, answer) in [
        (Ok(()), done()),
        (Err(ErrorCode::Refused), refused(ErrorCode::Refused)),
    ] {
        let ticket = rig.send(unlock(HARDWARE));
        let prompt = next(&shown, "the prompt shows");
        assert_eq!(prompt.thread.as_deref(), Some(UNLOCK));
        prompt.ends(user);
        assert_eq!(ticket.answer(), answer);
        rig.thread_ends(UNLOCK);
    }
}

#[test]
fn a_put_runs_while_unlock_waits() {
    let (rig, shown) = prompting();
    let ticket = rig.send(unlock(ANY));
    let prompt = next(&shown, "the prompt shows");
    assert_eq!(rig.ask(put(ANY, NAME, b"new")), done());
    assert_eq!(rig.ask(get(ANY, NAME)), found(b"new"));
    assert_eq!(ticket.try_answer(), None, "the user has not answered");
    prompt.ends(Ok(()));
    assert_eq!(ticket.answer(), done());
}

#[test]
fn a_second_unlock_is_busy() {
    let (rig, shown) = prompting();
    let first = rig.send(unlock(ANY));
    let prompt = next(&shown, "the prompt shows");
    assert_eq!(rig.ask(unlock(ANY)), refused(ErrorCode::Busy));
    assert!(shown.try_recv().is_err(), "the second shows nothing");
    prompt.ends(Ok(()));
    assert_eq!(first.answer(), done());
}

#[test]
fn an_unlocks_answer_finds_the_place_free() {
    // The answer of the first makes another, as an app that unlocks again at once.
    let rig = rig(FakeKeeper::good());
    let (second, second_answer) = call_by_hand(2, unlock(ANY), &Arc::default());
    let second = Mutex::new(Some(second));
    let again = Arc::clone(&rig.engine);
    let reply = HalfReply::new(
        1,
        true,
        Arc::default(),
        Arc::new(move |_, _| {
            let next = second.lock().expect("one answer").take();
            again.call(next.expect("one answer"));
        }),
    );
    let (method, payload) = unlock(ANY);
    let first = HalfCall::new(1, method, true, payload, reply);
    rig.engine.call(first);
    assert_eq!(next(&second_answer, "the second is answered"), done());
}

#[test]
fn a_cancel_during_the_check_shows_no_prompt() {
    let (keeper, runs, go) = FakeKeeper::good().blocking("has_hardware");
    let rig = rig(keeper);
    let ticket = rig.send(unlock(HARDWARE));
    next(&runs, "the strength is checked");
    rig.driver.cancel(&ticket);
    rig.driver.wait_for_hooks();
    go.send(()).expect("the check waits");
    rig.thread_ends(UNLOCK);
    assert_eq!(rig.calls(), ["has_hardware"]);
}

#[test]
fn a_cancelled_unlock_dismisses_the_prompt() {
    let (rig, shown) = prompting();
    let ticket = rig.send(unlock(ANY));
    let _prompt = next(&shown, "the prompt shows");
    rig.driver.cancel(&ticket);
    rig.driver.wait_for_hooks();
    // It ends by the hook alone: the test's end of the prompt says nothing.
    rig.thread_ends(UNLOCK);
    assert_eq!(ticket.try_answer(), None);
    let again = rig.send(unlock(ANY));
    next(&shown, "the prompt shows again").ends(Ok(()));
    assert_eq!(again.answer(), done());
}

#[test]
fn a_cancel_of_another_call_leaves_the_prompt() {
    let (rig, shown) = prompting();
    let ticket = rig.send(unlock(ANY));
    let prompt = next(&shown, "the prompt shows");
    rig.engine.cancel(ticket.id() + 1);
    prompt.ends(Ok(()));
    assert_eq!(ticket.answer(), done());
}

#[test]
fn an_unlock_cancelled_before_it_starts_shows_nothing() {
    let (rig, _shown) = prompting();
    let flag = Arc::new(AtomicBool::new(true));
    let (call, answer) = call_by_hand(1, unlock(ANY), &flag);
    rig.engine.call(call);
    assert!(answer.try_recv().is_err());
    assert!(rig.ended.try_recv().is_err(), "no thread was started");
    assert_eq!(rig.calls(), [""; 0]);
}

#[test]
fn a_close_dismisses_the_prompt() {
    let (rig, shown) = prompting();
    let (call, answer) = call_by_hand(1, unlock(ANY), &Arc::default());
    rig.engine.call(call);
    let _prompt = next(&shown, "the prompt shows");
    rig.engine.close();
    rig.thread_ends(UNLOCK);
    let answer = next(&answer, "the keeper's own answer");
    assert_eq!(answer, refused(ErrorCode::Refused));
}

#[test]
fn a_dropped_engine_dismisses_the_prompt() {
    // No driver, whose own close would end it too.
    let (shown_to, shown) = mpsc::channel();
    let mut keeper = FakeKeeper::good();
    keeper.on_unlock = waiting(shown_to);
    let engine = Bench::new().engine(keeper);
    let (call, answer) = call_by_hand(1, unlock(ANY), &Arc::default());
    engine.call(call);
    let _prompt = next(&shown, "the prompt shows");
    drop(engine);
    let answer = next(&answer, "the prompt is dismissed");
    assert_eq!(answer, refused(ErrorCode::Refused));
}

#[test]
fn a_panicking_hook_is_caught_at_the_drop() {
    let (hooked_to, hooked) = mpsc::channel();
    let (go, go_from) = mpsc::channel::<()>();
    let go_from = Mutex::new(go_from);
    let hooked_to = Mutex::new(hooked_to);
    let mut keeper = FakeKeeper::good();
    keeper.on_unlock = Box::new(move |cancel| {
        cancel.on_cancel(|| panic!("the hook's fault"));
        let _ = hooked_to.lock().expect("one unlock").send(());
        let _ = go_from
            .lock()
            .expect("one unlock")
            .recv_timeout(KEEPER_GUARD);
        Ok(())
    });
    let engine = Bench::new().engine(keeper);
    let (call, answer) = call_by_hand(1, unlock(ANY), &Arc::default());
    engine.call(call);
    next(&hooked, "the hook is set");
    drop(engine);
    go.send(()).expect("the unlock waits");
    assert_eq!(next(&answer, "the unlock ends"), done());
}

#[test]
fn a_panic_in_an_unlock_is_unavailable() {
    let has_panicked = AtomicBool::new(false);
    let mut keeper = FakeKeeper::good();
    keeper.on_unlock = Box::new(move |cancel| {
        cancel.on_cancel(|| {});
        assert!(has_panicked.swap(true, Ordering::SeqCst), "the first time");
        Ok(())
    });
    let rig = rig(keeper);
    assert_eq!(rig.ask(unlock(ANY)), refused(ErrorCode::Unavailable));
    assert_eq!(rig.ask(unlock(ANY)), done(), "the place is free");
}

#[test]
fn a_hook_drops_when_its_unlock_ends() {
    hook_drops(false);
    // Also when the keeper panics.
    hook_drops(true);
}

fn hook_drops(panics: bool) {
    struct Told(Sender<()>);
    impl Drop for Told {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    let (dropped_to, dropped) = mpsc::channel();
    let dropped_to = Mutex::new(dropped_to);
    let kept = Arc::new(Mutex::new(None));
    let keeps = Arc::clone(&kept);
    let mut keeper = FakeKeeper::good();
    keeper.on_unlock = Box::new(move |cancel| {
        let told = Told(dropped_to.lock().expect("one unlock").clone());
        cancel.on_cancel(move || drop(told));
        // A keeper that keeps the cancel longer than its unlock.
        *keeps.lock().expect("one unlock") = Some(cancel.clone());
        assert!(!panics, "the keeper's fault");
        Ok(())
    });
    let rig = rig(keeper);
    assert_eq!(rig.ask(unlock(ANY)).is_ok(), !panics);
    next(&dropped, "the hook dropped unrun");
    let kept = kept.lock().expect("the unlock ended").take();
    assert!(!kept.expect("the keeper kept it").is_cancelled());
}
