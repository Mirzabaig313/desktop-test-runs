//! A `CancelToken` against the calls it races, the bridges it serves, and a native side that
//! misuses it.

use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Barrier, Mutex, PoisonError};
use std::thread;

use super::super::{ECHO, SECRET, app, call, ok};
use super::{LONG, kind_and_id, token_bound_to};
use crate::App;
use crate::plugin::bridge::wiped_by;
use crate::plugin::{
    BlockingChannel, CancelToken, NativeSide, Outgoing, Payload, PluginError, TestNative,
};

// `CancelToken` crosses threads and is cloned per session: checked at compile time.
const _: fn() = || {
    fn shareable<T: Send + Sync + Clone>() {}
    shareable::<CancelToken>();
};

/// A native side that records each message's kind and id and answers nothing.
#[derive(Default)]
struct Recorder {
    record: Mutex<Vec<(&'static str, u64)>>,
}

impl Recorder {
    fn record(&self) -> Vec<(&'static str, u64)> {
        self.record
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn len(&self) -> usize {
        self.record
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

impl NativeSide for Recorder {
    fn send(&self, message: Outgoing) {
        let entry = kind_and_id(&message);
        self.record
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(entry);
    }
}

/// Spec §5.7. A repeated race: which side wins a round depends on the scheduling, so only the
/// property is asserted, in every round.
#[test]
fn a_cancel_racing_a_call_never_lets_it_out_after_cancel_returned() {
    let mut app = app();
    let recorder = Arc::new(Recorder::default());
    app.plugin_bridge()
        .set_native(Arc::clone(&recorder) as Arc<dyn NativeSide>);
    let blocking = app.update(|| ECHO.blocking());
    for round in 0..200u32 {
        let token = CancelToken::new();
        let start = recorder.len();
        let barrier = Arc::new(Barrier::new(2));
        let worker = {
            let (blocking, token, barrier) = (blocking.clone(), token.clone(), barrier.clone());
            thread::spawn(move || {
                barrier.wait();
                // Shifts the call against the cancel from round to round, so the rounds
                // spread over both orders; no assertion depends on where a round falls.
                for _ in 0..round % 16 {
                    thread::yield_now();
                }
                blocking.call_with(round, vec![1], LONG, &token)
            })
        };
        barrier.wait();
        token.cancel();
        let at_cancel = recorder.len();
        let result = worker.join().expect("the worker returns");
        let record = recorder.record();
        let this_round = &record[start..];
        assert!(
            record[at_cancel..].iter().all(|&(kind, _)| kind != "call"),
            "round {round}: a Call after cancel returned: {this_round:?}"
        );
        for (n, &(kind, id)) in this_round.iter().enumerate() {
            if kind == "call" {
                assert!(
                    this_round[n + 1..].contains(&("cancel", id)),
                    "round {round}: no Cancel after Call {id}: {this_round:?}"
                );
            }
        }
        assert_eq!(result, Err(PluginError::Cancelled), "round {round}");
    }
}

/// Forced: `cancel` has returned before the call starts.
#[test]
fn a_cancel_before_the_call_sends_nothing() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    native.answer("test.echo", |_, payload| Ok(payload.to_vec()));
    let blocking = app.update(|| ECHO.blocking());
    // A token that knows the bridge, so the refusal is the flag's, not a missing bridge's.
    let token = token_bound_to(&blocking);
    native.take();
    token.cancel();
    let late = thread::spawn(move || blocking.call_with(2, vec![2], LONG, &token));
    assert_eq!(late.join().expect("returns"), Err(PluginError::Cancelled));
    assert_eq!(native.take(), []);
}

/// An app whose native side answers `test.echo` with the payload, and that channel's blocking
/// front end.
fn echoing_app() -> (App, Arc<TestNative>, BlockingChannel) {
    let mut app = app();
    let native = TestNative::install(&mut app);
    native.answer("test.echo", |_, payload| Ok(payload.to_vec()));
    let blocking = app.update(|| ECHO.blocking());
    (app, native, blocking)
}

/// A call on app B's bridge with a token that serves app A's open bridge, made on a worker:
/// its result (or its panic, in debug builds). Asserts first, on either path, that its payload
/// was wiped (on a plain channel too) and that B's native side got nothing.
fn call_on_a_second_bridge() -> std::thread::Result<Result<Payload, PluginError>> {
    let (_a, _native_a, on_a) = echoing_app();
    let token = token_bound_to(&on_a);
    let (_b, native_b, on_b) = echoing_app();
    let caller = thread::spawn(move || {
        let mut result = None;
        // `wiped_by` counts on the thread that wipes: this one, before any panic.
        let wiped = wiped_by(|| {
            let call = AssertUnwindSafe(|| on_b.call_with(2, vec![7; 8], LONG, &token));
            result = Some(panic::catch_unwind(call));
        });
        (result.expect("ran"), wiped)
    });
    let (result, wiped) = caller.join().expect("the worker returns");
    assert_eq!(wiped, 8, "the refused payload is wiped");
    assert_eq!(native_b.take(), [], "nothing sent on B");
    result
}

/// Departure 4, release builds: the call fails closed.
#[cfg(not(debug_assertions))]
#[test]
fn a_token_serves_one_bridge() {
    let result = call_on_a_second_bridge().expect("no panic in release");
    assert_eq!(result, Err(PluginError::Cancelled));
}

/// Departure 4, debug builds: the same call names the mistake, after wiping the payload.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "one bridge")]
fn a_token_serves_one_bridge() {
    if let Err(panicked) = call_on_a_second_bridge() {
        panic::resume_unwind(panicked);
    }
}

/// Once its app is dropped (the bridge closed and gone), the token takes the next bridge.
#[test]
fn a_token_takes_the_next_bridge_once_its_app_is_dropped() {
    let (a, _native_a, on_a) = echoing_app();
    let token = token_bound_to(&on_a);
    drop(on_a);
    drop(a);
    let (_b, native_b, on_b) = echoing_app();
    let next = thread::spawn(move || on_b.call_with(2, vec![2], LONG, &token));
    assert_eq!(next.join().expect("answered"), ok(&[2]));
    assert_eq!(native_b.take(), [call(1, "test.echo", 2, false, &[2])]);
}

/// Decided in task 3: a closed bridge counts as gone even while a handle keeps it alive (an
/// activity recreated while a session's channel outlives it). A call made on the old bridge
/// afterwards ends `HostGone` and leaves the token where it is.
#[test]
fn a_token_takes_a_new_bridge_once_the_old_one_closed() {
    let (a, _native_a, on_a) = echoing_app();
    let token = token_bound_to(&on_a);
    // `on_a` keeps A's bridge alive; dropping the app closes it.
    drop(a);
    let (_b, native_b, on_b) = echoing_app();
    let calls = thread::spawn(move || {
        (
            on_b.call_with(2, vec![2], LONG, &token),
            on_a.call_with(3, vec![3], LONG, &token),
            on_b.call_with(4, vec![4], LONG, &token),
        )
    });
    assert_eq!(
        calls.join().expect("returns"),
        (ok(&[2]), Err(PluginError::HostGone), ok(&[4]))
    );
    assert_eq!(
        native_b.take(),
        [
            call(1, "test.echo", 2, false, &[2]),
            call(2, "test.echo", 4, false, &[4]),
        ]
    );
}

/// A native side that reads its caller's token from inside `send`, as no native side may.
#[cfg(debug_assertions)]
struct UsesTheToken {
    token: CancelToken,
}

#[cfg(debug_assertions)]
impl NativeSide for UsesTheToken {
    fn send(&self, _: Outgoing) {
        let _ = self.token.is_cancelled();
    }
}

/// M3: without the check the caller would wait on the lock it holds, forever.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "inside `NativeSide::send`")]
fn using_the_token_inside_send_panics_in_debug() {
    let mut app = app();
    let token = CancelToken::new();
    let native = UsesTheToken {
        token: token.clone(),
    };
    app.plugin_bridge().set_native(Arc::new(native));
    let blocking = app.update(|| ECHO.blocking());
    let caller = thread::spawn(move || blocking.call_with(1, vec![], LONG, &token));
    if let Err(panicked) = caller.join() {
        panic::resume_unwind(panicked);
    }
}

/// M7: a call cancelled but not yet taken by its caller when its native side is replaced owes
/// the new side no `Cancel` (it never heard of the call). Forced on one thread.
#[test]
fn a_cancel_owed_to_a_replaced_native_side_is_not_sent() {
    let (mut app, old, blocking) = echoing_app();
    let bridge = app.plugin_bridge();
    let token = token_bound_to(&blocking);
    old.take();
    let id = bridge
        .send_blocking(&SECRET, 1, vec![], Some(token.number()))
        .expect("sent");
    token.cancel();
    let new = TestNative::install(&mut app);
    assert_eq!(
        bridge.wait_for_answer(&SECRET, id, LONG),
        Err(PluginError::Cancelled)
    );
    assert_eq!(new.take(), [], "no Cancel to the new side");
    assert_eq!(old.take(), [call(id, "test.secret", 1, true, &[])]);
}

/// The same when the bridge closes instead (a pin: `close` lets go of the native side, so no
/// `Cancel` could go out anyway).
#[test]
fn a_cancel_owed_when_the_bridge_closes_is_not_sent() {
    let (app, native, blocking) = echoing_app();
    let bridge = app.plugin_bridge();
    let token = token_bound_to(&blocking);
    native.take();
    let id = bridge
        .send_blocking(&SECRET, 1, vec![], Some(token.number()))
        .expect("sent");
    token.cancel();
    bridge.close();
    assert_eq!(
        bridge.wait_for_answer(&SECRET, id, LONG),
        Err(PluginError::Cancelled)
    );
    assert_eq!(native.take(), [call(id, "test.secret", 1, true, &[])]);
}
