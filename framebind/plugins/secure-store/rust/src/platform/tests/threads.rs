//! The keeper's thread: a keeper that hangs or panics, a refused thread, and what a cancel, a close
//! and a drop do while it works.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf, PluginError};

use super::fake::{Entry, lock};
use super::{
    ANY, FakeKeeper, NAME, call_by_hand, clear, delete, done, found, get, next, put, refused, rig,
    security, unlock,
};
use crate::platform::testing::Bench;
use crate::platform::{ErrorCode, MAX_WORK_THREADS};

const WORK: &str = "framebind-store-work";

#[test]
fn the_keeper_works_on_its_own_thread() {
    let (name_to, name) = mpsc::channel();
    let keeper = FakeKeeper::good().when("get", move || {
        let _ = name_to.send(thread::current().name().map(str::to_owned));
        Ok(())
    });
    let rig = rig(keeper);
    for _ in 0..2 {
        assert!(rig.ask(get(ANY, NAME)).is_ok());
        let name = next(&name, "the keeper gets");
        assert_eq!(name.as_deref(), Some(WORK));
        // Nothing runs at rest.
        rig.thread_ends(WORK);
    }
}

#[test]
fn a_call_after_a_timed_out_one_is_busy_at_once() {
    // The app's deadline reaches a half as a cancel.
    let (keeper, runs, go) = FakeKeeper::good().blocking("get");
    let rig = rig(keeper.holding(NAME, Entry::basic(b"old")));
    let first = rig.send(get(ANY, NAME));
    next(&runs, "the keeper hangs");
    rig.driver.cancel(&first);
    for call in [
        get(ANY, NAME),
        put(ANY, NAME, b"new"),
        delete(NAME),
        clear(),
        security(ANY),
        unlock(ANY),
    ] {
        assert_eq!(rig.ask(call), refused(ErrorCode::Busy));
    }
    assert_eq!(rig.calls(), ["get"], "the keeper is asked nothing more");
    go.send(()).expect("the keeper waits");
    rig.thread_ends(WORK);
    go.send(()).expect("the keeper is there");
    assert_eq!(rig.ask(get(ANY, NAME)), found(b"old"));
}

#[test]
fn a_cancelled_put_stores_nothing_later() {
    let (keeper, runs, go) = FakeKeeper::good().blocking("look");
    let rig = rig(keeper);
    let ticket = rig.send(put(ANY, NAME, b"secret"));
    next(&runs, "the keeper looks");
    rig.driver.cancel(&ticket);
    rig.driver.wait_for_calls();
    go.send(()).expect("the keeper waits");
    rig.thread_ends(WORK);
    assert_eq!(rig.calls(), ["look", "count"]);
    assert_eq!(rig.entry(NAME), None);
}

#[test]
fn a_call_cancelled_before_it_runs_asks_nothing() {
    let rig = rig(FakeKeeper::good());
    let flag = Arc::new(AtomicBool::new(true));
    for (id, call) in [(1, clear()), (2, get(ANY, NAME))] {
        let (call, answer) = call_by_hand(id, call, &flag);
        rig.engine.call(call);
        assert!(answer.try_recv().is_err(), "a cancelled call has no answer");
    }
    assert_eq!(rig.calls(), [""; 0]);
    assert_eq!(rig.ask(clear()), done(), "the turn is free");
}

#[test]
fn cancel_and_close_return_while_the_keeper_blocks() {
    let (keeper, runs, go) = FakeKeeper::good().blocking("clear");
    let rig = rig(keeper);
    let ticket = rig.send(clear());
    next(&runs, "the keeper blocks");
    rig.driver.cancel(&ticket);
    rig.driver.wait_for_hooks();
    rig.driver.wait_for_calls();
    rig.driver.close();
    rig.driver.wait_for_hooks();
    assert!(rig.ended.try_recv().is_err(), "the keeper still blocks");
    go.send(()).expect("the keeper waits");
    rig.thread_ends(WORK);
}

#[test]
fn a_close_ends_the_wait_of_a_call() {
    let (keeper, runs, go) = FakeKeeper::good().blocking("clear");
    let rig = rig(keeper);
    let (call, answer) = call_by_hand(1, clear(), &Arc::default());
    let engine = Arc::clone(&rig.engine);
    let caller = thread::spawn(move || engine.call(call));
    next(&runs, "the keeper blocks");
    rig.engine.close();
    caller.join().expect("the caller returns");
    assert!(rig.ended.try_recv().is_err(), "the keeper still blocks");
    // Nothing begins any more.
    for (id, call) in [(2, get(ANY, NAME)), (3, unlock(ANY))] {
        let (call, answer) = call_by_hand(id, call, &Arc::default());
        rig.engine.call(call);
        assert_eq!(next(&answer, "an answer"), Err(PluginError::HostGone));
    }
    go.send(()).expect("the keeper waits");
    let closed = next(&answer, "its reply is let go");
    assert_eq!(closed, Err(PluginError::HostGone));
    assert_eq!(rig.calls(), ["clear"]);
}

#[test]
fn a_close_during_a_look_stores_nothing() {
    let (keeper, runs, go) = FakeKeeper::good().blocking("look");
    let rig = rig(keeper);
    let _ticket = rig.send(put(ANY, NAME, b"secret"));
    next(&runs, "the keeper looks");
    rig.driver.close();
    rig.driver.wait_for_calls();
    go.send(()).expect("the keeper waits");
    rig.thread_ends(WORK);
    assert_eq!(rig.calls(), ["look", "count"]);
    assert_eq!(rig.entry(NAME), None);
}

#[test]
fn a_cancel_that_never_comes_stores_nothing() {
    // A host sets the call's flag first. Here the half drops the `cancel` behind it.
    let (keeper, runs, go) = FakeKeeper::good().blocking("look");
    let rig = rig(keeper);
    let flag = Arc::new(AtomicBool::new(false));
    let (call, answer) = call_by_hand(1, put(ANY, NAME, b"secret"), &flag);
    let engine = Arc::clone(&rig.engine);
    let caller = thread::spawn(move || engine.call(call));
    next(&runs, "the keeper looks");
    flag.store(true, Ordering::SeqCst);
    go.send(()).expect("the keeper waits");
    caller
        .join()
        .expect("the caller returns when the keeper ended");
    assert_eq!(rig.calls(), ["look", "count"]);
    assert!(answer.try_recv().is_err(), "a cancelled call has no answer");
}

#[test]
fn a_dropped_engine_leaves_a_hanging_keeper() {
    struct Told(mpsc::Sender<Option<String>>);
    impl Drop for Told {
        fn drop(&mut self) {
            let _ = self.0.send(thread::current().name().map(str::to_owned));
        }
    }
    let (dropped_to, dropped) = mpsc::channel();
    let told = Told(dropped_to);
    let (runs_to, runs) = mpsc::channel();
    let (go, go_from) = mpsc::channel::<()>();
    let gate = Mutex::new(go_from);
    let keeper = FakeKeeper::good().when("clear", move || {
        let _keeps = &told;
        let _ = runs_to.send(());
        let gate = gate.lock().expect("one call at a time");
        let _ = gate.recv_timeout(super::KEEPER_GUARD);
        Ok(())
    });
    let engine = Bench::new().engine(keeper);
    let flag = Arc::new(AtomicBool::new(false));
    let (call, _answer) = call_by_hand(1, clear(), &flag);
    thread::scope(|scope| {
        scope.spawn(|| engine.call(call));
        next(&runs, "the keeper blocks");
        flag.store(true, Ordering::SeqCst);
        engine.cancel(1);
    });
    drop(engine);
    assert!(dropped.try_recv().is_err(), "its thread still has it");
    go.send(()).expect("the keeper waits");
    let on = next(&dropped, "the keeper drops");
    assert_eq!(on.as_deref(), Some(WORK));
}

#[test]
fn a_panic_in_the_keeper_is_unavailable() {
    for step in [
        "has_hardware",
        "look",
        "count",
        "put",
        "get",
        "delete",
        "clear",
        "security",
    ] {
        let has_panicked = AtomicBool::new(false);
        let keeper = FakeKeeper::good().when(step, move || {
            assert!(has_panicked.swap(true, Ordering::SeqCst), "the first time");
            Ok(())
        });
        let rig = rig(keeper);
        let call = || match step {
            "get" => get(ANY, NAME),
            "delete" => delete(NAME),
            "clear" => clear(),
            "security" => security(ANY),
            _ => put(super::HARDWARE, NAME, b"x"),
        };
        assert_eq!(rig.ask(call()), refused(ErrorCode::Unavailable), "{step}");
        assert!(rig.ask(call()).is_ok(), "the next call goes on: {step}");
    }
}

#[test]
fn a_panic_with_a_bad_payload_is_caught() {
    /// Panics again as the caught panic is dropped.
    struct Bomb;
    impl Drop for Bomb {
        fn drop(&mut self) {
            panic!("the panic's own drop");
        }
    }
    let rig = rig(FakeKeeper::good().when("clear", || std::panic::panic_any(Bomb)));
    for _ in 0..2 {
        assert_eq!(rig.ask(clear()), refused(ErrorCode::Unavailable));
        rig.thread_ends(WORK);
    }
}

#[test]
fn a_panic_in_the_reply_frees_the_turn() {
    let rig = rig(FakeKeeper::good());
    let host_panics = Arc::new(|_: u64, _: super::Answer| panic!("the host's fault"));
    let reply = HalfReply::new(1, true, Arc::default(), host_panics);
    let (method, payload) = clear();
    rig.engine
        .call(HalfCall::new(1, method, true, payload, reply));
    assert_eq!(rig.ask(clear()), done());
}

#[test]
fn a_refused_thread_is_unavailable() {
    let rig = rig(FakeKeeper::good());
    rig.engine.shared.seam.refuse(true);
    for call in [put(ANY, NAME, b"x"), get(ANY, NAME), clear(), unlock(ANY)] {
        assert_eq!(rig.ask(call), refused(ErrorCode::Unavailable));
    }
    assert_eq!(rig.calls(), [""; 0]);
    rig.engine.shared.seam.refuse(false);
    assert_eq!(rig.ask(put(ANY, NAME, b"x")), done(), "the turn is free");
    assert_eq!(rig.ask(unlock(ANY)), done(), "and so is the unlock's");
}

#[test]
fn the_keeper_does_one_thing_at_a_time() {
    // Even for a host that runs calls side by side: each waits its turn.
    let (at_once, most) = (AtomicUsize::new(0), Arc::new(AtomicUsize::new(0)));
    let seen = Arc::clone(&most);
    let keeper = FakeKeeper::good().when("clear", move || {
        seen.fetch_max(at_once.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        thread::yield_now();
        at_once.fetch_sub(1, Ordering::SeqCst);
        Ok(())
    });
    let rig = rig(keeper);
    thread::scope(|scope| {
        for id in 0..4 {
            let engine = &rig.engine;
            scope.spawn(move || {
                for turn in 0..50 {
                    let (call, answer) = call_by_hand(id * 50 + turn, clear(), &Arc::default());
                    engine.call(call);
                    assert_eq!(next(&answer, "every call is answered"), done());
                }
            });
        }
    });
    assert_eq!(most.load(Ordering::SeqCst), MAX_WORK_THREADS);
    assert_eq!(lock(&rig.store).calls.len(), 200);
}
