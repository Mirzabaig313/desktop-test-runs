//! Two engines in one process, as an app has them when its scene ends and comes back: they take
//! turns over one system.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;

use framebind_core::plugin::{PlatformHalf, PluginError};

use super::fake::{Entry, lock, rig_at};
use super::unlock::waiting;
use super::{ANY, FakeKeeper, NAME, call_by_hand, done, found, get, next, put, refused, unlock};
use crate::platform::testing::Bench;
use crate::platform::{ErrorCode, SecureStoreEngine};

/// A keeper over the same system as `keeper`.
fn beside(keeper: &FakeKeeper) -> FakeKeeper {
    FakeKeeper {
        store: Arc::clone(&keeper.store),
        ..FakeKeeper::good()
    }
}

#[test]
fn a_second_engine_is_busy_behind_a_closed_one() {
    let bench = Bench::new();
    let (first, runs, go) = FakeKeeper::good()
        .holding(NAME, Entry::basic(b"old"))
        .blocking("put");
    let second = rig_at(&bench, beside(&first));
    let first = rig_at(&bench, first);
    let _ticket = first.send(put(ANY, NAME, b"new"));
    next(&runs, "the first keeper puts");
    first.driver.close();
    first.driver.wait_for_calls();
    drop(first.engine);
    assert_eq!(second.ask(get(ANY, NAME)), refused(ErrorCode::Busy));
    assert!(!lock(&second.store).calls.contains(&"get"));
    go.send(()).expect("the first keeper waits");
    next(&first.ended, "the first engine's work ends");
    assert_eq!(second.ask(get(ANY, NAME)), found(b"new"));
}

#[test]
fn a_second_engine_waits_for_a_live_one() {
    let bench = Bench::new();
    let (first, runs, go) = FakeKeeper::good()
        .holding(NAME, Entry::basic(b"old"))
        .blocking("put");
    let second = rig_at(&bench, beside(&first));
    let first = rig_at(&bench, first);
    let put_new = first.send(put(ANY, NAME, b"new"));
    next(&runs, "the first keeper puts");
    let waits = second.send(get(ANY, NAME));
    // The first's own answer comes first, whenever the second one arrived.
    go.send(()).expect("the first keeper waits");
    assert_eq!(put_new.answer(), done());
    assert_eq!(waits.answer(), found(b"new"));
}

#[test]
fn a_waiting_call_ends_by_its_own_cancel() {
    let bench = Bench::new();
    let (first, runs, go) = FakeKeeper::good().blocking("put");
    let second = rig_at(&bench, beside(&first));
    let first = rig_at(&bench, first);
    let put_new = first.send(put(ANY, NAME, b"new"));
    next(&runs, "the first keeper puts");
    // The same id as the first's: only the second's own call ends.
    for ends in ["cancel", "close"] {
        let flag = Arc::new(AtomicBool::new(false));
        let (call, answer) = call_by_hand(put_new.id(), get(ANY, NAME), &flag);
        let engine = Arc::clone(&second.engine);
        let caller = thread::spawn(move || engine.call(call));
        if ends == "cancel" {
            flag.store(true, Ordering::SeqCst);
            second.engine.cancel(put_new.id());
            caller.join().expect("it returns");
            assert!(answer.try_recv().is_err());
        } else {
            second.engine.close();
            caller.join().expect("it returns");
            assert_eq!(answer.try_recv(), Ok(Err(PluginError::HostGone)));
        }
    }
    assert_eq!(put_new.try_answer(), None, "the first is still wanted");
    go.send(()).expect("the first keeper waits");
    assert_eq!(put_new.answer(), done());
    assert!(!lock(&second.store).calls.contains(&"get"));
}

#[test]
fn an_unlock_of_another_engine_is_busy_too() {
    let bench = Bench::new();
    let (shown_to, shown) = mpsc::channel();
    let mut keeper = FakeKeeper::good();
    keeper.on_unlock = waiting(shown_to);
    let second = rig_at(&bench, beside(&keeper));
    let first = rig_at(&bench, keeper);
    let waits = first.send(unlock(ANY));
    let prompt = next(&shown, "the prompt shows");
    assert_eq!(second.ask(unlock(ANY)), refused(ErrorCode::Busy));
    // Its close and a cancel of the same id leave the first's prompt.
    second.engine.cancel(waits.id());
    second.engine.close();
    prompt.ends(Ok(()));
    assert_eq!(waits.answer(), done());
}

#[test]
fn engines_over_one_type_share_their_turns() {
    // What an app's half does: `new` finds the place by the keeper's type. No other test makes an
    // engine over this type.
    use crate::platform::tests::wipes::MarkerKeeper;

    let (hangs, runs, go) = MarkerKeeper::hanging();
    let first = Arc::new(SecureStoreEngine::new(hangs));
    let second = SecureStoreEngine::new(MarkerKeeper::answering());
    let flag = Arc::new(AtomicBool::new(false));
    let (call, _answer) = call_by_hand(1, get(ANY, NAME), &flag);
    let engine = Arc::clone(&first);
    let caller = thread::spawn(move || engine.call(call));
    next(&runs, "the first keeper hangs");
    first.close();
    caller.join().expect("it returns");
    drop(first);
    let ask = || {
        let (call, answer) = call_by_hand(1, get(ANY, NAME), &Arc::default());
        second.call(call);
        next(&answer, "an answer")
    };
    assert_eq!(ask(), refused(ErrorCode::Busy));
    let third = SecureStoreEngine::new(MarkerKeeper::answering());
    let (call, answer) = call_by_hand(1, get(ANY, NAME), &Arc::default());
    third.call(call);
    assert_eq!(next(&answer, "an answer"), refused(ErrorCode::Busy));
    go.send(()).expect("the first keeper waits");
    let begun = std::time::Instant::now();
    while ask().is_err() {
        assert!(begun.elapsed() < super::HANG_GUARD, "the turn comes back");
        thread::yield_now();
    }
}

#[test]
fn a_cancelled_call_takes_no_turn() {
    // A cancel can come between a call's checks and its turn.
    let turns = Bench::new().engine(FakeKeeper::good());
    let turns = &turns.shared.turns;
    let (call, _answer) = call_by_hand(1, unlock(ANY), &Arc::new(AtomicBool::new(true)));
    let cancelled = Some(ErrorCode::Cancelled.into());
    assert_eq!(turns.begin_unlock(&call).err(), cancelled);
    assert_eq!(turns.begin_work(&call).err(), cancelled);
    let (call, _answer) = call_by_hand(2, unlock(ANY), &Arc::default());
    assert!(turns.begin_unlock(&call).expect("it is free").is_some());
}
