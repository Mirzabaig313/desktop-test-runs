//! Where each value ends, counted: delivered, handed back, or dropped once on the UI thread
//! (never in a scope's cleanup, never on a sender's thread unless it was handed back), with
//! its bytes wiped by its own `Drop`; and senders racing a delivery or the app's drop.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex, PoisonError, mpsc};
use std::thread::{self, ThreadId};

use zeroize::Zeroize;

use super::{WAIT, app_with, on_a_thread, recorder, scoped_recorder};
use crate::test_support::Bomb;
use crate::ui_channel::{UI_CHANNEL_CAPACITY, UiSendError, ui_channel};
use crate::{Scope, create_scope};

/// A value's secret bytes, shared so a test can read them after the value is gone.
type Secret = Arc<Mutex<Vec<u8>>>;

/// Makes [`Counted`] values and counts their drops, the threads they drop on, and whether
/// each one's bytes were wiped.
#[derive(Clone, Default)]
pub(super) struct Counter {
    drops: Arc<AtomicUsize>,
    threads: Arc<Mutex<Vec<ThreadId>>>,
    /// Each value's secret bytes.
    secrets: Arc<Mutex<Vec<Secret>>>,
}

impl Counter {
    pub(super) fn make(&self) -> Counted {
        let bytes = Arc::new(Mutex::new(b"secret".to_vec()));
        lock(&self.secrets).push(Arc::clone(&bytes));
        Counted {
            bytes,
            counter: self.clone(),
        }
    }

    pub(super) fn drops(&self) -> usize {
        self.drops.load(Ordering::SeqCst)
    }

    pub(super) fn drops_on(&self, thread: ThreadId) -> usize {
        lock(&self.threads).iter().filter(|t| **t == thread).count()
    }

    /// Whether every value made so far had its bytes wiped.
    fn all_wiped(&self) -> bool {
        lock(&self.secrets)
            .iter()
            .all(|bytes| lock(bytes).iter().all(|b| *b == 0))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A value that wipes its bytes, counts and records the thread it drops on.
pub(super) struct Counted {
    bytes: Secret,
    counter: Counter,
}

impl Drop for Counted {
    fn drop(&mut self) {
        lock(&self.bytes).zeroize();
        self.counter.drops.fetch_add(1, Ordering::SeqCst);
        lock(&self.counter.threads).push(thread::current().id());
    }
}

#[test]
fn undelivered_values_are_dropped_once_on_the_ui_thread() {
    let counter = Counter::default();
    let (mut app, ((scope, ended, _), (live, _))) =
        app_with(|| (scoped_recorder::<Counted>(), recorder::<Counted>()));
    let c = counter.clone();
    on_a_thread(move || (0..2).for_each(|_| ended.send(c.make()).unwrap()));
    app.update(|| scope.dispose());
    assert_eq!(counter.drops(), 0, "not in the scope's cleanup");
    assert!(!app.deliver_plugin());
    assert_eq!(counter.drops(), 2, "dropped at the delivery");
    let c = counter.clone();
    on_a_thread(move || (0..3).for_each(|_| live.send(c.make()).unwrap()));
    drop(app);
    assert_eq!(counter.drops(), 5, "dropped with the app, each once");
    let ui = thread::current().id();
    assert_eq!(counter.drops_on(ui), 5, "every drop on the UI thread");
    assert!(counter.all_wiped(), "each wiped by its own `Drop`");
}

#[test]
fn an_on_value_that_ends_its_own_scope_drops_the_rest_once_on_the_ui_thread() {
    let counter = Counter::default();
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    let (mut app, tx) = app_with(move || {
        let scope = create_scope(Scope::current());
        scope.run(|| {
            ui_channel(move |_: Counted| {
                r.set(r.get() + 1);
                scope.dispose();
            })
        })
    });
    let c = counter.clone();
    on_a_thread(move || (0..3).for_each(|_| tx.send(c.make()).unwrap()));
    assert!(app.deliver_plugin(), "the first value ran");
    assert_eq!(runs.get(), 1, "nothing ran after its scope ended");
    assert_eq!(counter.drops(), 3, "each value dropped once");
    let ui = thread::current().id();
    assert_eq!(counter.drops_on(ui), 3, "on the UI thread");
    assert!(!app.plugin_work_pending());
    assert!(!app.deliver_plugin());
}

#[test]
fn a_panicking_on_value_drops_each_value_once_on_the_ui_thread() {
    let counter = Counter::default();
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    let (mut app, tx) = app_with(move || {
        ui_channel(move |_: Counted| {
            r.set(r.get() + 1);
            assert!(r.get() != 1, "the first value panics");
        })
    });
    let c = counter.clone();
    on_a_thread(move || (0..3).for_each(|_| tx.send(c.make()).unwrap()));
    let delivered = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    let panic = delivered.expect_err("the panic reaches the delivery's caller");
    let message = panic.downcast_ref::<&str>().copied();
    assert_eq!(message, Some("the first value panics"));
    assert_eq!(runs.get(), 3, "the values behind it still ran");
    assert_eq!(
        counter.drops(),
        3,
        "each value dropped once, the panicking one too"
    );
    let ui = thread::current().id();
    assert_eq!(counter.drops_on(ui), 3, "on the UI thread");
    assert!(counter.all_wiped());
    assert!(!app.plugin_work_pending());
}

#[test]
fn a_send_racing_a_delivery_is_delivered_exactly_once() {
    let (mut app, (tx, seen)) = app_with(recorder::<u32>);
    for round in 0..300 {
        let start = Arc::new(Barrier::new(2));
        let (tx, go) = (tx.clone(), Arc::clone(&start));
        let sender = thread::spawn(move || {
            go.wait();
            (0..20).for_each(|n| tx.send(round * 20 + n).unwrap());
        });
        start.wait();
        app.deliver_plugin();
        sender.join().expect("the sender ends");
        app.deliver_plugin();
        let got: Vec<u32> = seen.borrow_mut().drain(..).collect();
        let sent: Vec<u32> = (round * 20..round * 20 + 20).collect();
        assert_eq!(got, sent, "round {round}: each value once, in order");
    }
}

/// What a sender racing the app's drop saw: values queued, values handed back, its thread.
struct RaceSeen {
    queued: usize,
    back: usize,
    thread: ThreadId,
}

/// Sends `Counted` values from `counter` until `send` refuses one, at most one more than a
/// receiver's capacity, so the loop ends even if the app's drop never closed the inbox. A
/// value refused as `Full` (the queue filled before the drop) is handed back; the sender then
/// waits, bounded, for the drop and expects its next send to be `Closed`. A value handed back
/// drops here, on the sender's thread.
fn send_until_closed(
    tx: &crate::UiSender<Counted>,
    counter: &Counter,
    dropped: &mpsc::Receiver<()>,
) -> RaceSeen {
    let (mut queued, mut back) = (0, 0);
    let mut closed = false;
    for _ in 0..=UI_CHANNEL_CAPACITY {
        match tx.send(counter.make()) {
            Ok(()) => queued += 1,
            Err(UiSendError::Full(_)) => {
                back += 1;
                break;
            }
            Err(UiSendError::Closed(_)) => {
                back += 1;
                closed = true;
                break;
            }
        }
    }
    if !closed {
        dropped.recv_timeout(WAIT).expect("the app is dropped");
        let refused = tx.send(counter.make());
        assert!(
            matches!(refused, Err(UiSendError::Closed(_))),
            "closed after the drop"
        );
        back += 1;
    }
    RaceSeen {
        queued,
        back,
        thread: thread::current().id(),
    }
}

#[test]
fn a_send_racing_the_app_drop_is_handed_back_or_dropped_once() {
    let ui = thread::current().id();
    for round in 0..50 {
        let counter = Counter::default();
        let (app, (tx, _seen)) = app_with(recorder::<Counted>);
        let start = Arc::new(Barrier::new(2));
        let (was_dropped, dropped) = mpsc::channel();
        let (c, go) = (counter.clone(), Arc::clone(&start));
        let sender = thread::spawn(move || {
            go.wait();
            send_until_closed(&tx, &c, &dropped)
        });
        start.wait();
        drop(app);
        // The sender may have seen `Closed` already and stopped listening.
        was_dropped.send(()).ok();
        let seen = sender.join().expect("the sender ends");
        let sent = seen.queued + seen.back;
        assert_eq!(counter.drops(), sent, "round {round}: each value once");
        assert_eq!(
            counter.drops_on(seen.thread),
            seen.back,
            "round {round}: only those handed back"
        );
        assert_eq!(
            counter.drops_on(ui),
            seen.queued,
            "round {round}: the queued on the UI thread"
        );
        assert!(counter.all_wiped(), "round {round}");
    }
}

#[test]
fn a_send_between_its_checks_and_its_push_holds_off_the_close() {
    let counter = Counter::default();
    let (app, (tx, _seen)) = app_with(recorder::<Counted>);
    let shared = tx.inbox.upgrade().expect("the inbox lives");
    let (parked_tx, parked) = mpsc::channel();
    let (go_tx, go) = mpsc::channel::<()>();
    let go = Mutex::new(go);
    shared.park_before_push(Box::new(move || {
        parked_tx.send(()).ok();
        lock(&go).recv_timeout(WAIT).expect("released");
    }));
    let c = counter.clone();
    let sender = thread::spawn(move || tx.send(c.make()).is_ok());
    parked
        .recv_timeout(WAIT)
        .expect("the sender parks after its checks, before its push");
    assert!(
        shared.is_locked(),
        "it holds the inbox's lock there: `close` cannot come between"
    );
    assert_eq!(counter.drops(), 0);
    go_tx.send(()).expect("the sender waits");
    drop(shared);
    // The close takes the lock only after the push: the value is in the queue it takes.
    drop(app);
    assert!(
        sender.join().expect("the sender ends"),
        "the send was accepted"
    );
    assert_eq!(counter.drops(), 1, "dropped once");
    assert_eq!(
        counter.drops_on(thread::current().id()),
        1,
        "by the close, on the UI thread"
    );
}

#[test]
fn a_second_panic_whose_payload_panics_on_drop_does_not_stop_the_delivery() {
    let ran: Rc<RefCell<Vec<u8>>> = Rc::default();
    let r = ran.clone();
    let (mut app, tx) = app_with(move || {
        ui_channel(move |v: u8| match v {
            1 => panic!("the first panic"),
            2 => std::panic::panic_any(Bomb::new()),
            _ => r.borrow_mut().push(v),
        })
    });
    for v in 1..=3 {
        tx.send(v).unwrap();
    }
    let delivered = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    let payload = delivered.expect_err("the first panic is re-raised");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"the first panic"));
    assert_eq!(
        *ran.borrow(),
        [3],
        "the value after them ran in the same delivery"
    );
    assert!(!app.plugin_work_pending());
}
