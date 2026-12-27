//! Blocking calls: a `BlockingChannel` used from another thread, and its `CancelToken`.

use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{ECHO, SECRET, app, call, ok, record, seen};
use crate::plugin::bridge::wiped_by;
use crate::plugin::{
    BlockingChannel, CancelToken, Channel, NativeSide, Outgoing, PluginBridge, PluginError,
    TestNative,
};

mod cancel_races;

/// A timeout no test reaches: the calls below end by their reply, a cancel or `close`.
const LONG: Duration = Duration::from_secs(30);

/// Yields until `done` holds; fails the test after 10 s instead of hanging.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        thread::yield_now();
    }
}

/// Runs `f` on a new thread, returning once that thread has started.
fn spawn_call<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> JoinHandle<T> {
    let (started_tx, started_rx) = mpsc::channel();
    let caller = thread::spawn(move || {
        started_tx.send(()).expect("test alive");
        f()
    });
    started_rx.recv().expect("the caller started");
    caller
}

/// Takes what the native side got until `n` calls arrived: each call's method and id. Any
/// other message fails the test.
fn take_calls(native: &TestNative, n: usize) -> Vec<(u32, u64)> {
    let mut calls = Vec::new();
    wait_until("the calls were sent", || {
        for message in native.take() {
            match message {
                Outgoing::Call { id, method, .. } => calls.push((method, id)),
                other => panic!("unexpected {other:?}"),
            }
        }
        calls.len() >= n
    });
    assert_eq!(calls.len(), n, "{calls:?}");
    calls
}

/// Waits until `n` callers are parked on the bridge's condition variable (not merely sent).
fn wait_parked(bridge: &PluginBridge, n: usize) {
    wait_until("the callers parked", || bridge.parked_callers() == n);
}

fn id_of(calls: &[(u32, u64)], method: u32) -> u64 {
    calls
        .iter()
        .find_map(|&(m, id)| (m == method).then_some(id))
        .expect("the method was called")
}

#[test]
fn a_blocking_call_from_another_thread_gets_its_reply() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    // A UI call first: the blocking front end shares the id counter.
    app.update(|| ECHO.call(1, vec![], |_| {}));
    fn shareable<T: Send + Sync + Clone>(_: &T) {}
    let blocking = app.update(|| ECHO.blocking());
    shareable(&blocking);
    shareable(&bridge);
    let caller = thread::spawn(move || blocking.call(4, vec![7], Duration::from_secs(30)));
    let id = loop {
        let sent = native.take();
        if let Some(id) = sent.iter().find_map(|m| match m {
            Outgoing::Call { id, method: 4, .. } => Some(*id),
            _ => None,
        }) {
            break id;
        }
        thread::yield_now();
    };
    assert_eq!(id, 2);
    assert!(
        !bridge.reply(id, Ok(vec![8])),
        "no UI callback waits for it"
    );
    assert_eq!(caller.join().expect("the caller returns"), ok(&[8]));
    assert!(!bridge.reply(id, Ok(vec![8])), "answered");
}

#[test]
fn a_blocking_call_times_out_and_cancels() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let blocking = app.update(|| ECHO.blocking());
    let caller = thread::spawn(move || blocking.call(4, vec![7], Duration::from_millis(20)));
    assert_eq!(caller.join().expect("returns"), Err(PluginError::TimedOut));
    assert_eq!(
        native.take(),
        [
            call(1, "test.echo", 4, false, &[7]),
            Outgoing::Cancel {
                id: 1,
                channel: "test.echo"
            },
        ]
    );
    assert!(!bridge.reply(1, Ok(vec![1])), "a late reply is ignored");
}

#[test]
fn blocking_calls_without_a_native_side_or_over_the_limit_fail_at_once() {
    let mut app = app();
    let blocking = app.update(|| ECHO.blocking());
    let small = app.update(|| Channel::plain("t").max_message(1).blocking());
    let caller = thread::spawn(move || {
        (
            blocking.call(1, vec![], Duration::from_secs(30)),
            small.call(1, vec![0; 2], Duration::from_secs(30)),
        )
    });
    assert_eq!(
        caller.join().expect("returns"),
        (Err(PluginError::Missing), Err(PluginError::TooLarge))
    );
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "UI thread")]
fn a_blocking_call_on_the_ui_thread_panics_in_debug() {
    let mut app = app();
    let blocking = app.update(|| ECHO.blocking());
    let _ = blocking.call(1, vec![], Duration::from_millis(1));
}

#[cfg(debug_assertions)]
#[test]
fn a_call_with_a_token_wipes_before_it_panics() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let mut app = app();
    let native = TestNative::install(&mut app);
    let blocking = app.update(|| SECRET.blocking());
    let call = || blocking.call_with(1, vec![7; 8], LONG, &CancelToken::new());
    let wiped = wiped_by(|| {
        let panic = catch_unwind(AssertUnwindSafe(call)).expect_err("it is the UI thread");
        let message = panic.downcast_ref::<String>().expect("a message");
        assert!(message.contains("UI thread"), "{message}");
    });
    assert_eq!(wiped, 8);
    assert_eq!(native.take(), []);
}

#[test]
fn a_blocking_call_without_a_native_side_is_missing_at_once() {
    let mut app = app();
    let blocking = app.update(|| ECHO.blocking());
    let caller = thread::spawn(move || blocking.call(1, vec![], Duration::from_secs(30)));
    assert_eq!(caller.join().expect("returns"), Err(PluginError::Missing));
    assert!(!app.plugin_work_pending(), "not held");
    let native = TestNative::install(&mut app);
    assert_eq!(native.take(), []);
}

#[test]
fn cancelling_a_token_wakes_its_parked_calls_and_cancels_each() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let blocking = app.update(|| SECRET.blocking());
    let token = CancelToken::new();
    let callers: Vec<_> = (1..=2u32)
        .map(|method| {
            let (blocking, token) = (blocking.clone(), token.clone());
            spawn_call(move || blocking.call_with(method, vec![method as u8; 4], LONG, &token))
        })
        .collect();
    let mut ids: Vec<u64> = take_calls(&native, 2).iter().map(|&(_, id)| id).collect();
    wait_parked(&bridge, 2);
    // The test thread is the UI thread (it made the app).
    token.cancel();
    for caller in callers {
        assert_eq!(caller.join().expect("woken"), Err(PluginError::Cancelled));
    }
    let mut cancelled: Vec<u64> = native
        .take()
        .iter()
        .map(|m| match m {
            Outgoing::Cancel {
                id,
                channel: "test.secret",
            } => *id,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    cancelled.sort_unstable();
    ids.sort_unstable();
    assert_eq!(cancelled, ids, "one cancel per call");
    let wiped = wiped_by(|| {
        for &id in &ids {
            assert!(!bridge.reply(id, Ok(vec![9; 8])), "a late reply is dropped");
        }
    });
    assert_eq!(wiped, 16, "each late reply is wiped");
    assert!(token.is_cancelled());
}

#[test]
fn a_call_with_a_cancelled_token_fails_at_once_and_sends_nothing() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let blocking = app.update(|| ECHO.blocking());
    let token = CancelToken::new();
    token.cancel();
    // `wiped_by` counts on the thread that wipes: the caller's.
    let caller = thread::spawn(move || {
        let mut result = None;
        let wiped = wiped_by(|| result = Some(blocking.call_with(1, vec![7; 8], LONG, &token)));
        (result.expect("ran"), wiped)
    });
    let (result, wiped) = caller.join().expect("returns");
    assert_eq!(result, Err(PluginError::Cancelled));
    assert_eq!(
        wiped, 8,
        "the refused payload is wiped, on a plain channel too"
    );
    assert_eq!(native.take(), []);
}

/// A message's kind and id, as the recording native sides below keep them.
fn kind_and_id(message: &Outgoing) -> (&'static str, u64) {
    match *message {
        Outgoing::Call { id, .. } => ("call", id),
        Outgoing::Cancel { id, .. } => ("cancel", id),
        _ => ("other", 0),
    }
}

/// A native side that, on a `Call`, tells the test and blocks until the test releases it, then
/// records it: a `Call` is recorded when its hand-over ends. Other messages are recorded as
/// they come; the test may record its own moments too.
struct Gate {
    record: Mutex<Vec<(&'static str, u64)>>,
    entered: Mutex<mpsc::Sender<()>>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl Gate {
    fn push(&self, entry: (&'static str, u64)) {
        self.record
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(entry);
    }

    fn position(&self, entry: (&'static str, u64)) -> Option<usize> {
        let record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        record.iter().position(|&e| e == entry)
    }
}

impl NativeSide for Gate {
    fn send(&self, message: Outgoing) {
        let (kind, id) = kind_and_id(&message);
        if kind == "call" {
            let entered = self.entered.lock().unwrap_or_else(PoisonError::into_inner);
            entered.send(()).expect("test alive");
            let release = self.release.lock().unwrap_or_else(PoisonError::into_inner);
            release
                .recv_timeout(Duration::from_secs(10))
                .expect("the test releases the send");
        }
        self.push((kind, id));
    }
}

/// Forced: the canceller is known to wait on the token's lock (a test probe in `cancel` saw
/// it held) while the caller is inside `send`; only then is the send released.
#[test]
fn a_cancel_never_overtakes_its_call() {
    let mut app = app();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate = Arc::new(Gate {
        record: Mutex::default(),
        entered: Mutex::new(entered_tx),
        release: Mutex::new(release_rx),
    });
    app.plugin_bridge()
        .set_native(Arc::clone(&gate) as Arc<dyn NativeSide>);
    let blocking = app.update(|| ECHO.blocking());
    let token = CancelToken::new();
    let t = token.clone();
    let worker = thread::spawn(move || blocking.call_with(1, vec![1], LONG, &t));
    // The call is registered and its `Call` is in the native side's hands.
    entered_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the call is being sent");
    let contended = token.report_a_contended_cancel();
    let canceller = {
        let gate = Arc::clone(&gate);
        thread::spawn(move || {
            token.cancel();
            gate.push(("cancel returned", 0));
        })
    };
    contended
        .recv_timeout(Duration::from_secs(10))
        .expect("cancel found the token's lock held by the call being sent");
    release_tx.send(()).expect("the native side waits");
    canceller.join().expect("cancel returns");
    assert_eq!(worker.join().expect("woken"), Err(PluginError::Cancelled));
    let id = gate.record.lock().unwrap_or_else(PoisonError::into_inner)[0].1;
    let handed_over = gate.position(("call", id)).expect("the call");
    let returned = gate
        .position(("cancel returned", 0))
        .expect("cancel returned");
    let cancelled = gate.position(("cancel", id)).expect("its cancel");
    assert!(
        handed_over < returned,
        "cancel returned before its call was handed over"
    );
    assert!(handed_over < cancelled, "the cancel came before its call");
}

#[test]
fn cancel_touches_only_its_tokens_calls() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let seen = seen();
    let s = record(&seen);
    app.update(|| ECHO.call(1, vec![], s));
    let echo = app.update(|| ECHO.blocking());
    let secret = app.update(|| SECRET.blocking());
    let (a, b) = (CancelToken::new(), CancelToken::new());
    let plain = {
        let echo = echo.clone();
        spawn_call(move || echo.call(2, vec![], LONG))
    };
    let on_b = {
        let b = b.clone();
        spawn_call(move || secret.call_with(3, vec![], LONG, &b))
    };
    let on_a = {
        let a = a.clone();
        spawn_call(move || echo.call_with(4, vec![], LONG, &a))
    };
    let calls = take_calls(&native, 4);
    wait_parked(&bridge, 3);
    a.cancel();
    assert_eq!(on_a.join().expect("woken"), Err(PluginError::Cancelled));
    let cancel_a = Outgoing::Cancel {
        id: id_of(&calls, 4),
        channel: "test.echo",
    };
    assert_eq!(native.take(), [cancel_a]);
    assert!(bridge.reply(id_of(&calls, 1), Ok(vec![11])));
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [ok(&[11])]);
    assert!(!bridge.reply(id_of(&calls, 2), Ok(vec![12])));
    assert_eq!(plain.join().expect("answered"), ok(&[12]));
    assert!(!bridge.reply(id_of(&calls, 3), Ok(vec![13])));
    assert_eq!(on_b.join().expect("answered"), ok(&[13]));
    assert!(!b.is_cancelled());
    assert_eq!(native.take(), []);
}

#[test]
fn a_token_cancelled_with_nothing_in_flight_sends_nothing() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    native.answer("test.echo", |_, payload| Ok(payload.to_vec()));
    let blocking = app.update(|| ECHO.blocking());
    CancelToken::new().cancel();
    assert_eq!(native.take(), []);
    let used = CancelToken::new();
    let (b, t) = (blocking.clone(), used.clone());
    let first = thread::spawn(move || b.call_with(1, vec![1], LONG, &t));
    assert_eq!(first.join().expect("answered"), ok(&[1]));
    used.cancel();
    used.cancel();
    assert_eq!(native.take(), [call(1, "test.echo", 1, false, &[1])]);
    // The next session is not poisoned.
    let next = CancelToken::new();
    let later = thread::spawn(move || {
        (
            blocking.call(2, vec![2], LONG),
            blocking.call_with(3, vec![3], LONG, &next),
        )
    });
    assert_eq!(later.join().expect("answered"), (ok(&[2]), ok(&[3])));
    assert_eq!(
        native.take(),
        [
            call(2, "test.echo", 2, false, &[2]),
            call(3, "test.echo", 3, false, &[3]),
        ]
    );
}

/// A token that served one answered call on `blocking`'s bridge, so it remembers that bridge.
/// The native side must answer `blocking`'s channel.
fn token_bound_to(blocking: &BlockingChannel) -> CancelToken {
    let token = CancelToken::new();
    let (b, t) = (blocking.clone(), token.clone());
    let first = thread::spawn(move || b.call_with(1, vec![1], LONG, &t));
    assert_eq!(first.join().expect("answered"), ok(&[1]));
    token
}

/// Forced on one thread: the reply is in the call's slot and its caller has not taken it when
/// the cancel runs. (A caller that already took its reply has no entry left to cancel.)
#[test]
fn a_reply_that_came_first_wins() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    native.answer("test.echo", |_, payload| Ok(payload.to_vec()));
    let bridge = app.plugin_bridge();
    let blocking = app.update(|| ECHO.blocking());
    let token = token_bound_to(&blocking);
    native.take();
    // Answered from inside `send`: the reply fills the slot before anyone waits for it.
    let id = bridge
        .send_blocking(&ECHO, 2, vec![5], Some(token.number()))
        .expect("sent");
    token.cancel();
    assert_eq!(bridge.wait_for_answer(&ECHO, id, LONG), ok(&[5]));
    assert_eq!(
        native.take(),
        [call(id, "test.echo", 2, false, &[5])],
        "no cancel for an answered call"
    );
}

#[test]
fn a_cancelled_token_fails_cancelled_even_on_a_closed_bridge() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let blocking = app.update(|| ECHO.blocking());
    let token = CancelToken::new();
    let (b, t) = (blocking.clone(), token.clone());
    let caller = spawn_call(move || b.call_with(1, vec![], LONG, &t));
    take_calls(&native, 1);
    wait_parked(&bridge, 1);
    bridge.close();
    assert_eq!(caller.join().expect("woken"), Err(PluginError::HostGone));
    token.cancel();
    let late = thread::spawn(move || {
        (
            blocking.call_with(2, vec![], LONG, &token),
            blocking.call(3, vec![], LONG),
        )
    });
    assert_eq!(
        late.join().expect("returns"),
        (Err(PluginError::Cancelled), Err(PluginError::HostGone))
    );
    assert_eq!(native.take(), []);
}

#[test]
fn a_cancel_token_debug_shows_no_payload() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let blocking = app.update(|| SECRET.blocking());
    let token = CancelToken::new();
    let (b, t) = (blocking.clone(), token.clone());
    let caller = spawn_call(move || b.call_with(1, b"hunter2".to_vec(), LONG, &t));
    take_calls(&native, 1);
    wait_parked(&bridge, 1);
    for shown in [format!("{token:?}"), format!("{blocking:?}")] {
        assert!(
            !shown.contains("hunter2") && !shown.contains("104, 117"),
            "{shown}"
        );
    }
    assert!(format!("{token:?}").contains("cancelled: false"));
    token.cancel();
    assert!(format!("{token:?}").contains("cancelled: true"));
    assert_eq!(caller.join().expect("woken"), Err(PluginError::Cancelled));
}
