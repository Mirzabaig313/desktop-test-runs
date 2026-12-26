//! Windows' source over a system the test drives: its answers through the engine, two callbacks at
//! once, and a stop while one runs.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::PluginError;
use framebind_plugin_connectivity::NetworkKind;
use framebind_plugin_connectivity::platform::{CHANGED, ConnectivityEngine, NetworkSource, STATE};
use framebind_test::plugin::half::HalfDriver;
use framebind_test::wire_vectors::{hex_field, pairs, sections};

use crate::hint_rules::ConnectivityHint;
use crate::hint_source::{HintSource, Hints, OnSystemChange, Registration};

/// A hang guard only: every wait ends by the event it waits for.
const LONG: Duration = Duration::from_secs(10);

const ONLINE: ConnectivityHint = ConnectivityHint {
    level: 3,
    cost: 1,
    approaching_data_limit: 0,
    over_data_limit: 0,
    roaming: 0,
};
const OFFLINE: ConnectivityHint = ConnectivityHint { level: 1, ..ONLINE };
const UNKNOWN: ConnectivityHint = ConnectivityHint { level: 0, ..ONLINE };

const WIFI_BYTES: [u8; 3] = [1, 0, 1];
const OFFLINE_BYTES: [u8; 3] = [0, 0, 0];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `work` on a thread of its own; the receiver gives whether it ended without a panic.
fn run(work: impl FnOnce() + Send + 'static) -> Receiver<bool> {
    let (ended_to, ended) = mpsc::channel();
    thread::spawn(move || {
        let ended = thread::spawn(work).join().is_ok();
        let _ = ended_to.send(ended);
    });
    ended
}

/// Whether the work of [`run`] ended without a panic. A wait that never ends fails the test.
fn ended(work: &Receiver<bool>) -> bool {
    work.recv_timeout(LONG).expect("the work ends in time")
}

/// Parks one read: tells when it is there, then waits for the release.
struct Gate {
    entered: Sender<()>,
    release: Receiver<()>,
}

#[derive(Default)]
struct FakeState {
    /// `None` on a system without the functions.
    hint: Option<ConnectivityHint>,
    /// Of the default route's interface.
    interface_type: Option<u32>,
    /// The callbacks of the hint's registrations, and those of the routes'.
    callbacks: Vec<OnSystemChange>,
    route_callbacks: Vec<OnSystemChange>,
    /// Each registration asked for, in order.
    asked: Vec<&'static str>,
    /// The one the system refuses.
    refused: Option<&'static str>,
    /// The callbacks that run now.
    running: usize,
    /// The registrations whose cancel began, and those whose cancel returned.
    cancels_begun: usize,
    cancels_done: usize,
    /// Parks the next read after it took the hint.
    gate: Option<Gate>,
}

/// A Windows the test drives.
#[derive(Default)]
struct FakeHints {
    state: Mutex<FakeState>,
    changed: Condvar,
}

impl FakeHints {
    /// A Windows at `hint` whose Wi-Fi carries the default route.
    fn at(hint: Option<ConnectivityHint>) -> Arc<FakeHints> {
        let hints = FakeHints::default();
        let mut state = lock(&hints.state);
        state.hint = hint;
        state.interface_type = Some(71);
        drop(state);
        Arc::new(hints)
    }

    fn end_of(hints: &Arc<FakeHints>) -> Arc<dyn Hints> {
        Arc::new(FakeEnd(Arc::clone(hints)))
    }

    fn set(&self, hint: ConnectivityHint) {
        lock(&self.state).hint = Some(hint);
    }

    /// Runs the hint's first callback on this thread, as Windows does at a change.
    fn call_back(&self) {
        let callback = Arc::clone(&lock(&self.state).callbacks[0]);
        self.run_callback(callback);
    }

    /// Runs the routes' first callback on this thread.
    fn call_back_route(&self) {
        let callback = Arc::clone(&lock(&self.state).route_callbacks[0]);
        self.run_callback(callback);
    }

    fn run_callback(&self, callback: OnSystemChange) {
        lock(&self.state).running += 1;
        callback();
        drop(callback);
        lock(&self.state).running -= 1;
        self.changed.notify_all();
    }

    fn change_to(self: &Arc<Self>, hint: ConnectivityHint) {
        self.set(hint);
        let hints = Arc::clone(self);
        assert!(ended(&run(move || hints.call_back())));
    }

    fn wait_until(&self, is_so: impl Fn(&FakeState) -> bool, what: &str) {
        let (state, waited) = self
            .changed
            .wait_timeout_while(lock(&self.state), LONG, |state| !is_so(state))
            .unwrap_or_else(PoisonError::into_inner);
        drop(state);
        assert!(!waited.timed_out(), "{what}");
    }
}

struct FakeEnd(Arc<FakeHints>);

impl Hints for FakeEnd {
    fn hint(&self) -> Option<ConnectivityHint> {
        let mut state = lock(&self.0.state);
        let hint = state.hint;
        let gate = state.gate.take();
        drop(state);
        if let Some(gate) = gate {
            let _ = gate.entered.send(());
            let _ = gate.release.recv_timeout(LONG);
        }
        hint
    }

    fn interface_type(&self) -> Option<u32> {
        lock(&self.0.state).interface_type
    }

    fn register_hint(&self, on_change: OnSystemChange) -> Option<Box<dyn Registration>> {
        let registration = self.ask("hint")?;
        lock(&self.0.state).callbacks.push(Arc::clone(&on_change));
        self.0.run_callback(on_change);
        Some(registration)
    }

    fn register_routes(&self, on_change: OnSystemChange) -> Option<Box<dyn Registration>> {
        let registration = self.ask("route")?;
        lock(&self.0.state).route_callbacks.push(on_change);
        Some(registration)
    }
}

impl FakeEnd {
    /// A registration for `what`; `None` on a system without the functions or that refuses it.
    fn ask(&self, what: &'static str) -> Option<Box<dyn Registration>> {
        let mut state = lock(&self.0.state);
        state.asked.push(what);
        state.hint?;
        (state.refused != Some(what))
            .then(|| Box::new(FakeRegistration(Arc::clone(&self.0))) as Box<dyn Registration>)
    }
}

struct FakeRegistration(Arc<FakeHints>);

impl Registration for FakeRegistration {}

impl Drop for FakeRegistration {
    /// Waits for a running callback, as `CancelMibChangeNotify2` does.
    fn drop(&mut self) {
        lock(&self.0.state).cancels_begun += 1;
        self.0.changed.notify_all();
        self.0
            .wait_until(|state| state.running == 0, "a running callback ends");
        lock(&self.0.state).cancels_done += 1;
        self.0.changed.notify_all();
    }
}

/// A driver of the engine over `hints`, as `ConnectivityHalf` holds it on Windows.
fn driver(hints: &Arc<FakeHints>) -> HalfDriver {
    let source = HintSource::new(FakeHints::end_of(hints));
    HalfDriver::new(Arc::new(ConnectivityEngine::new(source)))
}

const VECTORS: &str = include_str!("../../../wire-vectors.txt");

/// The hint and the interface's type that read as the state of a vector's fields.
fn hint_of(fields: &str) -> (ConnectivityHint, Option<u32>) {
    let pairs = pairs(fields).expect("a vector's fields are pairs");
    let value = |key: &str| {
        pairs
            .iter()
            .find_map(|(name, value)| (*name == key).then_some(*value))
            .expect("every state has the three fields")
    };
    let interface_type = match value("kind") {
        "none" => None,
        "wifi" => Some(71),
        "cellular" => Some(243),
        "wired" => Some(6),
        "other" => Some(1),
        kind => panic!("a kind this test does not know: {kind}"),
    };
    let level = match (value("online"), interface_type) {
        ("true", _) => 3,
        (_, Some(_)) => 4,
        (_, None) => 1,
    };
    let cost = if value("metered") == "true" { 3 } else { 1 };
    let hint = ConnectivityHint {
        level,
        cost,
        ..ONLINE
    };
    (hint, interface_type)
}

#[test]
fn every_reply_and_event_is_its_vector() {
    let (valid, _) = sections(VECTORS).expect("every vector line has three parts");
    let mut checked = [0, 0];
    for vector in &valid {
        let is_event = match vector.name {
            "state-reply" => false,
            "changed" => true,
            _ => continue,
        };
        checked[usize::from(is_event)] += 1;
        let bytes = hex_field(vector.hex).expect("a vector's hex");
        let (hint, interface_type) = hint_of(vector.fields);
        let hints = FakeHints::at(Some(hint));
        lock(&hints.state).interface_type = interface_type;
        let driver = driver(&hints);
        if is_event {
            let sent = driver.listen().wait_next();
            assert_eq!((sent.event, sent.payload), (CHANGED, bytes));
        } else {
            assert_eq!(driver.call(STATE, Vec::new()).answer(), Ok(bytes));
        }
    }
    assert!(checked.iter().all(|count| *count >= 5), "{checked:?}");
}

#[test]
fn a_call_reads_the_hint() {
    let hints = FakeHints::at(Some(ONLINE));
    let driver = driver(&hints);
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Ok(WIFI_BYTES.to_vec()));
    hints.set(OFFLINE);
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Ok(OFFLINE_BYTES.to_vec()));
    assert!(
        lock(&hints.state).callbacks.is_empty(),
        "a read registers nothing"
    );
}

#[test]
fn a_windows_with_no_hint_is_missing() {
    let driver = driver(&FakeHints::at(None));
    let log = driver.listen();
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Err(PluginError::Missing));
    driver.unlisten();
    driver.wait_for_hooks();
    assert_eq!(log.take(), Vec::new());
}

#[test]
fn a_watch_follows_the_hint() {
    let hints = FakeHints::at(Some(ONLINE));
    let driver = driver(&hints);
    let log = driver.listen();
    let sent = log.wait_next();
    assert_eq!((sent.event, sent.payload), (CHANGED, WIFI_BYTES.to_vec()));
    hints.change_to(UNKNOWN);
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Err(PluginError::Missing), "not known, not offline");
    assert_eq!(log.take(), Vec::new(), "no event says so");
    hints.change_to(OFFLINE);
    assert_eq!(log.wait_next().payload, OFFLINE_BYTES);
    driver.unlisten();
    driver.wait_for_hooks();
    assert_eq!(lock(&hints.state).cancels_done, 2);
}

#[test]
fn a_dropped_source_ends_its_registration() {
    let hints = FakeHints::at(Some(ONLINE));
    let source = HintSource::new(FakeHints::end_of(&hints));
    source.start(Arc::new(|_| {})).expect("the fake registers");
    drop(source);
    assert_eq!(lock(&hints.state).cancels_done, 2);
}

/// Parks the next read of `hints`: what tells that it is there, and what releases it.
fn park_next_read(hints: &FakeHints) -> (Receiver<()>, Sender<()>) {
    let (entered_to, entered) = mpsc::channel();
    let (release_to, release) = mpsc::channel();
    lock(&hints.state).gate = Some(Gate {
        entered: entered_to,
        release,
    });
    (entered, release_to)
}

#[test]
fn of_two_callbacks_the_newest_reading_is_last() {
    let hints = FakeHints::at(Some(ONLINE));
    let mut source = HintSource::new(FakeHints::end_of(&hints));
    let (at_the_second, second_is) = mpsc::channel();
    source.waiting = Some(at_the_second.clone());
    let reports = Arc::new(Mutex::new(Vec::new()));
    let reported = Arc::clone(&reports);
    source
        .start(Arc::new(move |state| {
            lock(&reported).push(state.map(|state| state.kind));
        }))
        .expect("the fake registers");
    lock(&reports).clear();
    // The hint's callback read the online hint and stopped before its report; the routes' comes.
    let (entered, release) = park_next_read(&hints);
    let first = Arc::clone(&hints);
    let first = run(move || first.call_back());
    entered
        .recv_timeout(LONG)
        .expect("the first callback reads");
    hints.set(OFFLINE);
    let second = Arc::clone(&hints);
    let second = run(move || {
        second.call_back_route();
        let _ = at_the_second.send(());
    });
    // The second waits for its turn; without one it has reported by now.
    second_is
        .recv_timeout(LONG)
        .expect("the second callback runs");
    release.send(()).expect("the first callback waits");
    assert!(ended(&first), "the first callback ends");
    assert!(ended(&second), "the second callback ends");
    assert_eq!(
        *lock(&reports),
        vec![Some(NetworkKind::Wifi), Some(NetworkKind::None)]
    );
}

#[test]
fn a_stop_during_a_callback_takes_no_lock_of_it() {
    let hints = FakeHints::at(Some(ONLINE));
    let source = Arc::new(HintSource::new(FakeHints::end_of(&hints)));
    source.start(Arc::new(|_| {})).expect("the fake registers");
    let (entered, release) = park_next_read(&hints);
    let calling = Arc::clone(&hints);
    let calling = run(move || calling.call_back());
    entered.recv_timeout(LONG).expect("the callback reads");
    let stopping = Arc::clone(&source);
    let stopping = run(move || stopping.stop());
    // The stop reaches the cancel while the callback runs, and only the cancel waits for it.
    hints.wait_until(|state| state.cancels_begun == 1, "the cancel begins");
    assert_eq!(lock(&hints.state).cancels_done, 0);
    release.send(()).expect("the callback waits");
    assert!(ended(&calling), "the callback ends");
    assert!(ended(&stopping), "the stop ends");
    assert_eq!(lock(&hints.state).cancels_done, 2);
}

#[test]
fn a_panicked_report_does_not_end_the_reports() {
    let hints = FakeHints::at(Some(ONLINE));
    let source = HintSource::new(FakeHints::end_of(&hints));
    let (reports_to, reports) = mpsc::channel();
    source
        .start(Arc::new(move |state| {
            let state = state.expect("the hint is known");
            assert!(state.online, "a test's panic in the report");
            let _ = reports_to.send(state);
        }))
        .expect("the fake registers");
    reports.recv_timeout(LONG).expect("the first report");
    hints.set(OFFLINE);
    let callback = Arc::clone(&lock(&hints.state).callbacks[0]);
    assert!(
        !ended(&run(move || callback())),
        "the hint's module catches it on Windows"
    );
    hints.change_to(ONLINE);
    reports.recv_timeout(LONG).expect("a later report");
}

#[test]
fn a_change_of_route_alone_is_reported() {
    // A cable into a laptop on Wi-Fi: online and unrestricted before and after.
    let hints = FakeHints::at(Some(ONLINE));
    let driver = driver(&hints);
    let log = driver.listen();
    assert_eq!(log.wait_next().payload, WIFI_BYTES);
    lock(&hints.state).interface_type = Some(6);
    let calling = Arc::clone(&hints);
    assert!(ended(&run(move || calling.call_back_route())));
    assert_eq!(log.wait_next().payload, [1, 0, 3], "wired");
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Ok(vec![1, 0, 3]));
    let calling = Arc::clone(&hints);
    assert!(ended(&run(move || calling.call_back_route())));
    assert_eq!(
        log.take(),
        Vec::new(),
        "a route that changes nothing sends nothing"
    );
}

#[test]
fn routes_are_registered_before_the_hint() {
    // The hint's registration brings the first report, so no change after that one is missed.
    let hints = FakeHints::at(Some(ONLINE));
    let source = HintSource::new(FakeHints::end_of(&hints));
    source.start(Arc::new(|_| {})).expect("the fake registers");
    assert_eq!(lock(&hints.state).asked, ["route", "hint"]);
}

#[test]
fn a_refused_registration_undoes_the_other() {
    for (refused, undone) in [("route", 0), ("hint", 1)] {
        let hints = FakeHints::at(Some(ONLINE));
        lock(&hints.state).refused = Some(refused);
        let source = HintSource::new(FakeHints::end_of(&hints));
        let started = source.start(Arc::new(|_| {}));
        assert_eq!(started, Err(PluginError::Missing), "without the {refused}");
        assert_eq!(
            lock(&hints.state).cancels_done,
            undone,
            "without the {refused}"
        );
        source.stop();
        assert_eq!(
            lock(&hints.state).cancels_done,
            undone,
            "nothing is left to stop"
        );
    }
}
