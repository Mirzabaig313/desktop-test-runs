//! The wake hook (`App::set_wake`): nothing at rest, one wake per delivery cycle, a wake for a
//! value sent before the hook, the hook replaced and released, and a hook that panics or uses
//! the channel itself.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use framebind_render::color::Rgba;
use framebind_text::TextStyle;

use super::{WAIT, app_with, on_a_thread, painter, recorder, scoped_recorder};
use crate::ui_channel::inbox::MAX_INBOX_VALUES;
use crate::ui_channel::{UI_CHANNEL_CAPACITY, UiSendError, UiSender, ui_channel};
use crate::{App, BuildCx, signal};

const MS: i64 = 1_000_000;

/// A wake hook that counts its calls and sends `()` on a channel for each.
struct TestHook {
    calls: Arc<AtomicUsize>,
    woke: mpsc::Receiver<()>,
}

impl TestHook {
    /// Sets a new counting hook on `app`.
    fn set_on(app: &mut App) -> TestHook {
        let calls = Arc::new(AtomicUsize::new(0));
        let (tx, woke) = mpsc::channel();
        let c = Arc::clone(&calls);
        app.set_wake(Arc::new(move || {
            c.fetch_add(1, Ordering::SeqCst);
            // The test may have stopped listening.
            tx.send(()).ok();
        }));
        TestHook { calls, woke }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

#[test]
fn no_send_no_wake() {
    let (mut app, _channel) = app_with(recorder::<u32>);
    let hook = TestHook::set_on(&mut app);
    for n in 1..=10 {
        assert!(app.frame(n * 16 * MS).is_none(), "no frame at rest");
    }
    for _ in 0..3 {
        assert!(!app.deliver_plugin());
    }
    assert_eq!(app.next_deadline_ns(), None);
    assert_eq!(hook.calls(), 0, "no send, no wake");
}

#[test]
fn several_sends_before_a_delivery_wake_once() {
    let (mut app, (tx, seen)) = app_with(recorder::<u32>);
    let hook = TestHook::set_on(&mut app);
    let first = tx.clone();
    on_a_thread(move || (0..5).for_each(|n| first.send(n).unwrap()));
    assert_eq!(hook.calls(), 1, "five sends, one wake");
    assert!(app.deliver_plugin());
    on_a_thread(move || tx.send(5).unwrap());
    assert_eq!(hook.calls(), 2, "the delivery allowed the next wake");
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [0, 1, 2, 3, 4, 5]);
}

#[test]
fn a_send_during_a_delivery_wakes_again_and_waits_for_the_next() {
    let seen: Rc<Cell<Option<u32>>> = Rc::default();
    let s = seen.clone();
    let (mut app, tx) = app_with(move || {
        let again: Rc<Cell<Option<UiSender<u32>>>> = Rc::default();
        let a = again.clone();
        let tx = ui_channel(move |v: u32| {
            s.set(Some(v));
            if let Some(again) = a.take() {
                again.send(2).unwrap();
            }
        });
        again.set(Some(tx.clone()));
        tx
    });
    let hook = TestHook::set_on(&mut app);
    tx.send(1).unwrap();
    assert!(app.deliver_plugin());
    assert_eq!(seen.get(), Some(1), "the second waits");
    assert_eq!(hook.calls(), 2, "the send during the delivery woke again");
    assert!(app.deliver_plugin());
    assert_eq!(seen.get(), Some(2));
}

#[test]
fn set_wake_wakes_at_once_when_values_wait() {
    let seen: Rc<Cell<Option<u32>>> = Rc::default();
    let s = seen.clone();
    let mut app = App::new(painter(), move || {
        ui_channel(move |v: u32| s.set(Some(v))).send(3).unwrap();
        |cx: &mut BuildCx| cx.element()
    });
    let hook = TestHook::set_on(&mut app);
    assert_eq!(
        hook.calls(),
        1,
        "a value sent in the build wakes at `set_wake`"
    );
    assert!(app.deliver_plugin());
    assert_eq!(seen.get(), Some(3));
    let (mut idle, _channel) = app_with(recorder::<u32>);
    let hook = TestHook::set_on(&mut idle);
    assert_eq!(hook.calls(), 0, "nothing queued, no wake");
}

#[test]
fn replacing_the_hook_calls_only_the_new_one() {
    let (mut app, (tx, _seen)) = app_with(recorder::<u32>);
    let old = TestHook::set_on(&mut app);
    let new = TestHook::set_on(&mut app);
    on_a_thread(move || tx.send(1).unwrap());
    assert_eq!((old.calls(), new.calls()), (0, 1));
}

/// An app at rest that shows `value` in a text, and a channel that writes it.
fn app_showing_a_value() -> (App, UiSender<u32>) {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        let value = signal(0_u32);
        o.set(Some(ui_channel(move |v| value.set(v))));
        move |cx: &mut BuildCx| {
            cx.text(
                move || value.get().to_string(),
                || (TextStyle::new(16.0), Rgba(0, 0, 0, 255)),
            )
        }
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    assert!(app.frame(16 * MS).is_none(), "then the app is at rest");
    (app, out.take().expect("built"))
}

#[test]
fn a_value_at_rest_wants_one_frame_then_none() {
    let (mut app, tx) = app_showing_a_value();
    let hook = TestHook::set_on(&mut app);
    let sender = std::thread::spawn(move || tx.send(7).unwrap());
    hook.woke
        .recv_timeout(WAIT)
        .expect("the send wakes the host");
    sender.join().expect("the sender ends");
    assert!(
        app.frame(32 * MS).is_some(),
        "the woken frame delivers and draws it"
    );
    assert!(app.frame(48 * MS).is_none(), "then none");
}

#[test]
fn a_value_that_changes_nothing_draws_nothing() {
    let (mut app, (tx, _seen)) = app_with(|| {
        let tx = ui_channel(|_: u32| {});
        (tx, ())
    });
    assert!(app.frame(16 * MS).is_none());
    tx.send(1).unwrap();
    assert!(
        app.deliver_plugin(),
        "a callback ran: the host asks for a frame"
    );
    assert!(app.frame(32 * MS).is_none(), "the frame draws nothing");
}

#[test]
fn the_apps_drop_releases_the_hook() {
    let (mut app, (tx, _seen)) = app_with(recorder::<u32>);
    let held = Arc::new(());
    let h = Arc::clone(&held);
    let calls = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&calls);
    app.set_wake(Arc::new(move || {
        let _held = &h;
        c.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(Arc::strong_count(&held), 2);
    drop(app);
    assert_eq!(Arc::strong_count(&held), 1, "the drop released the hook");
    assert!(matches!(tx.send(1), Err(UiSendError::Closed(1))));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "a refused send wakes nothing"
    );
}

#[test]
fn the_hook_may_send_and_read_without_deadlock() {
    let (mut app, (tx, seen)) = app_with(recorder::<u32>);
    let clone: Arc<Mutex<Option<UiSender<u32>>>> = Arc::new(Mutex::new(Some(tx.clone())));
    let c = Arc::clone(&clone);
    let (woke, was_woken) = mpsc::channel();
    app.set_wake(Arc::new(move || {
        let taken = c.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(sender) = taken {
            assert!(!sender.is_closed());
            sender.send(2).unwrap();
        }
        woke.send(()).ok();
    }));
    on_a_thread(move || tx.send(1).unwrap());
    was_woken
        .recv_timeout(WAIT)
        .expect("the hook ran and finished");
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [1, 2]);
    drop(clone);
}

#[test]
fn a_panicking_hook_leaves_the_channel_working_and_wakes_again() {
    let (mut app, (tx, seen)) = app_with(recorder::<u32>);
    let calls = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&calls);
    app.set_wake(Arc::new(move || {
        let n = c.fetch_add(1, Ordering::SeqCst);
        assert!(n != 0, "the first wake panics");
    }));
    let first = tx.clone();
    let sent = std::thread::spawn(move || first.send(1)).join();
    assert!(sent.is_err(), "the hook's panic reaches the sender");
    assert!(!tx.is_closed(), "the inbox is not poisoned");
    on_a_thread(move || tx.send(2).unwrap());
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "the failed wake is asked for again"
    );
    assert!(app.deliver_plugin());
    assert_eq!(
        *seen.borrow(),
        [1, 2],
        "the value of the panicking send was queued once"
    );
}

#[test]
fn a_full_inbox_of_dead_values_is_freed_by_the_delivery_its_wake_asks_for() {
    let (mut app, receivers) =
        app_with(|| (0..17).map(|_| scoped_recorder::<u8>()).collect::<Vec<_>>());
    let hook = TestHook::set_on(&mut app);
    for (_, tx, _) in &receivers[..16] {
        for _ in 0..UI_CHANNEL_CAPACITY {
            tx.send(1).unwrap();
        }
    }
    assert_eq!(16 * UI_CHANNEL_CAPACITY, MAX_INBOX_VALUES);
    app.update(|| {
        receivers[..16]
            .iter()
            .for_each(|(scope, _, _)| scope.dispose())
    });
    let (_, live, seen) = &receivers[16];
    assert!(
        matches!(live.send(7), Err(UiSendError::Full(7))),
        "full of dead values"
    );
    assert_eq!(hook.calls(), 1, "the cycle's one wake was asked for");
    // The delivery the wake leads to: it drops the dead values, runs nothing.
    assert!(!app.deliver_plugin());
    assert!(!app.plugin_work_pending());
    assert!(seen.borrow().is_empty());
    live.send(7).unwrap();
    assert_eq!(hook.calls(), 2);
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [7]);
}

#[test]
fn a_send_while_a_delivery_runs_its_callbacks_wakes_again() {
    let (inside_tx, inside) = mpsc::channel();
    let (sent_tx, sent) = mpsc::channel::<()>();
    let seen: Rc<RefCell<Vec<u32>>> = Rc::default();
    let s = seen.clone();
    let (mut app, tx) = app_with(move || {
        ui_channel(move |v: u32| {
            s.borrow_mut().push(v);
            if v == 1 {
                // The delivery has taken the queue: hold its callback until the other thread sent.
                inside_tx.send(()).ok();
                sent.recv_timeout(WAIT).expect("the other thread sent");
            }
        })
    });
    let hook = TestHook::set_on(&mut app);
    tx.send(1).unwrap();
    assert_eq!(hook.calls(), 1);
    let other = tx.clone();
    let sender = std::thread::spawn(move || {
        inside
            .recv_timeout(WAIT)
            .expect("the delivery runs its callback");
        other.send(2).unwrap();
        sent_tx.send(()).ok();
    });
    assert!(app.deliver_plugin());
    sender.join().expect("the sender ends");
    assert_eq!(
        *seen.borrow(),
        [1],
        "sent after the queue was taken: not in this delivery"
    );
    assert_eq!(hook.calls(), 2, "it asked for a wake again");
    assert!(app.plugin_work_pending());
    assert!(app.deliver_plugin());
    assert_eq!(*seen.borrow(), [1, 2], "the next delivery runs it");
}
