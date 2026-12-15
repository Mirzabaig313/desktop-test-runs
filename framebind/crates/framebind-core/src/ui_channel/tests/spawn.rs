//! `spawn`: `work` on a pool thread, `done` on the UI thread at a delivery; a full queue, a
//! panicking `work`, no order between results, nothing left registered, an ended or disposed
//! scope, the app's drop, and a wake hook that panics in a job's send.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::{self, ThreadId};

use super::drops::Counter;
use super::{WAIT, app_with, recorder};
use crate::test_support::Bomb;
use crate::ui_channel::pool::WorkerStep;
use crate::ui_channel::{
    SPAWN_QUEUE_CAPACITY, SPAWN_THREADS, UiInbox, UiSender, spawn, ui_channel, ui_inbox,
};
use crate::{App, Scope, after, create_scope, on_cleanup, signal};

/// Sets a wake hook on `app` that sends `()` for each call.
fn wakes(app: &mut App) -> mpsc::Receiver<()> {
    let (tx, woke) = mpsc::channel();
    app.set_wake(Arc::new(move || {
        tx.send(()).ok();
    }));
    woke
}

/// Waits for a wake, then delivers.
fn deliver_when_woken(app: &mut App, woke: &mpsc::Receiver<()>) -> bool {
    woke.recv_timeout(WAIT).expect("a result wakes the host");
    app.deliver_plugin()
}

/// An app at rest, its inbox, and its wake messages.
fn spawning_app() -> (App, Rc<UiInbox>, mpsc::Receiver<()>) {
    let (mut app, inbox) = app_with(ui_inbox);
    let woke = wakes(&mut app);
    (app, inbox, woke)
}

/// A `work` that reports its start, then runs until released (or a hang guard ends).
fn blocked_work(started: &mpsc::Sender<()>) -> (impl FnOnce() + Send + 'static, mpsc::Sender<()>) {
    let started = started.clone();
    let (release, released) = mpsc::channel::<()>();
    let work = move || {
        started.send(()).ok();
        released.recv_timeout(WAIT).ok();
    };
    (work, release)
}

/// Reports each step the app's pool threads reach.
fn pool_steps(inbox: &UiInbox) -> mpsc::Receiver<WorkerStep> {
    let (tx, steps) = mpsc::channel();
    let tx = Mutex::new(tx);
    inbox.pool().park_workers(move |step| {
        tx.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(step)
            .ok();
    });
    steps
}

fn wait_for_idle(steps: &mpsc::Receiver<WorkerStep>) {
    loop {
        if steps.recv_timeout(WAIT).expect("a pool thread reports") == WorkerStep::Idle {
            return;
        }
    }
}

/// `work`'s thread and its name, and `done`'s thread.
type WhereItRan = (ThreadId, Option<String>, ThreadId);

#[test]
fn spawn_runs_work_off_the_ui_thread_and_done_on_it() {
    let (mut app, _inbox, woke) = spawning_app();
    let got: Rc<RefCell<Option<WhereItRan>>> = Rc::default();
    let g = got.clone();
    let queued = app.update(move || {
        spawn(
            || {
                let me = thread::current();
                (me.id(), me.name().map(str::to_owned))
            },
            move |(id, name)| *g.borrow_mut() = Some((id, name, thread::current().id())),
        )
    });
    assert!(queued);
    assert!(deliver_when_woken(&mut app, &woke));
    let (work_on, name, done_on) = got.take().expect("done ran");
    let ui = thread::current().id();
    assert_ne!(work_on, ui, "work runs off the UI thread");
    assert_eq!(name.as_deref(), Some("framebind-spawn"));
    assert_eq!(done_on, ui, "done runs on the UI thread");
}

#[test]
fn spawn_returns_false_when_the_queue_is_full() {
    let (mut app, inbox, woke) = spawning_app();
    let dones = Rc::new(Cell::new(0));
    let (started_tx, started) = mpsc::channel();
    let mut releases = Vec::new();
    for _ in 0..SPAWN_THREADS {
        let (work, release) = blocked_work(&started_tx);
        let d = dones.clone();
        assert!(app.update(move || spawn(work, move |()| d.set(d.get() + 1))));
        releases.push(release);
    }
    for _ in 0..SPAWN_THREADS {
        started.recv_timeout(WAIT).expect("both run");
    }
    for _ in 0..SPAWN_QUEUE_CAPACITY {
        let d = dones.clone();
        assert!(app.update(move || spawn(|| {}, move |()| d.set(d.get() + 1))));
    }
    let receivers = inbox.receiver_count();
    let counter = Counter::default();
    let (w, d) = (counter.make(), counter.make());
    let refused = app.update(move || spawn(move || drop(w), move |()| drop(d)));
    assert!(!refused, "the queue is full");
    assert_eq!(
        counter.drops(),
        2,
        "work and done dropped before `spawn` returned"
    );
    assert_eq!(
        counter.drops_on(thread::current().id()),
        2,
        "on the UI thread"
    );
    assert_eq!(inbox.receiver_count(), receivers, "nothing registered");
    releases.into_iter().for_each(|r| r.send(()).unwrap());
    let all = SPAWN_THREADS + SPAWN_QUEUE_CAPACITY;
    while dones.get() < all {
        deliver_when_woken(&mut app, &woke);
    }
    assert_eq!(dones.get(), all, "each done once");
}

#[test]
fn a_panicking_work_is_re_raised_by_the_delivery_and_runs_no_done() {
    let (mut app, inbox, woke) = spawning_app();
    let steps = pool_steps(&inbox);
    let receivers = inbox.receiver_count();
    let ran = Rc::new(Cell::new(false));
    let r = ran.clone();
    let panicked_on: Arc<Mutex<Option<ThreadId>>> = Arc::default();
    let p = Arc::clone(&panicked_on);
    assert!(app.update(move || {
        spawn(
            move || -> u32 {
                *p.lock().unwrap_or_else(PoisonError::into_inner) = Some(thread::current().id());
                std::panic::panic_any("the work panics")
            },
            move |_| r.set(true),
        )
    }));
    woke.recv_timeout(WAIT)
        .expect("the panic's payload wakes the host");
    let delivered = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    let payload = delivered.expect_err("the delivery re-raises the panic");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"the work panics"));
    assert!(!ran.get(), "done did not run");
    assert_eq!(inbox.receiver_count(), receivers, "the receiver is freed");
    // The thread that ran the panicking job goes idle again: it is still live.
    wait_for_idle(&steps);
    let next: Rc<Cell<Option<ThreadId>>> = Rc::default();
    let n = next.clone();
    assert!(app.update(move || spawn(|| thread::current().id(), move |id| n.set(Some(id)))));
    assert!(deliver_when_woken(&mut app, &woke));
    let first = *panicked_on.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(
        next.get(),
        first,
        "the same, still live, pool thread ran the next job"
    );
    assert_eq!(
        inbox.pool().take_handles().len(),
        1,
        "no thread was replaced"
    );
}

#[test]
fn results_carry_no_promised_order() {
    let (mut app, _inbox, woke) = spawning_app();
    let order: Rc<RefCell<Vec<u8>>> = Rc::default();
    let (second_done, wait_second) = mpsc::channel::<()>();
    let o = order.clone();
    assert!(app.update(move || {
        spawn(
            move || {
                wait_second
                    .recv_timeout(WAIT)
                    .expect("the second's done ran");
            },
            move |()| o.borrow_mut().push(1),
        )
    }));
    let o = order.clone();
    assert!(app.update(move || {
        spawn(
            || {},
            move |()| {
                o.borrow_mut().push(2);
                second_done.send(()).ok();
            },
        )
    }));
    while order.borrow().len() < 2 {
        deliver_when_woken(&mut app, &woke);
    }
    assert_eq!(*order.borrow(), [2, 1], "the second's done ran first");
}

#[test]
fn spawn_frees_its_receiver() {
    let (mut app, inbox, woke) = spawning_app();
    let (nodes, receivers) = (app.live_reactive_nodes(), inbox.receiver_count());
    let ran = Rc::new(Cell::new(false));
    let r = ran.clone();
    assert!(app.update(move || spawn(|| 5, move |v| r.set(v == 5))));
    assert!(deliver_when_woken(&mut app, &woke));
    assert!(ran.get());
    assert_eq!(app.live_reactive_nodes(), nodes, "no scope or node left");
    assert_eq!(inbox.receiver_count(), receivers, "no receiver left");
}

#[test]
fn done_does_not_run_after_the_scope_ends() {
    let (mut app, inbox, _woke) = spawning_app();
    let steps = pool_steps(&inbox);
    let counter = Counter::default();
    let (release, released) = mpsc::channel::<()>();
    let worked_on: Arc<Mutex<Option<ThreadId>>> = Arc::default();
    let (c, w) = (counter.clone(), Arc::clone(&worked_on));
    let ran = Rc::new(Cell::new(false));
    let r = ran.clone();
    let scope = app.update(move || {
        let scope = create_scope(None);
        let work = move || {
            released.recv_timeout(WAIT).ok();
            *w.lock().unwrap_or_else(PoisonError::into_inner) = Some(thread::current().id());
            c.make()
        };
        assert!(scope.run(|| spawn(work, move |_| r.set(true))));
        scope
    });
    app.update(|| scope.dispose());
    release.send(()).unwrap();
    wait_for_idle(&steps);
    let pool_thread = worked_on
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .expect("worked");
    assert_eq!(counter.drops(), 1, "the result was handed back and dropped");
    assert_eq!(counter.drops_on(pool_thread), 1, "on the pool thread");
    assert!(!app.deliver_plugin());
    assert!(!ran.get(), "done never ran");
}

#[test]
fn spawn_in_a_disposed_scope_returns_false_and_runs_nothing() {
    let (mut app, inbox, _woke) = spawning_app();
    let counter = Counter::default();
    let (w, d) = (counter.make(), counter.make());
    let worked = Arc::new(AtomicBool::new(false));
    let k = Arc::clone(&worked);
    let queued = app.update(move || {
        let scope = create_scope(None);
        scope.run(|| {
            scope.dispose();
            let work = move || {
                k.store(true, Ordering::SeqCst);
                drop(w);
            };
            spawn(work, move |()| drop(d))
        })
    });
    assert!(!queued);
    assert_eq!(counter.drops(), 2, "both dropped before `spawn` returned");
    assert_eq!(
        counter.drops_on(thread::current().id()),
        2,
        "on the UI thread"
    );
    assert!(!worked.load(Ordering::SeqCst));
    assert!(
        inbox.pool().take_handles().is_empty(),
        "no pool thread started"
    );
}

#[test]
fn the_apps_drop_ends_the_pool() {
    let (mut app, inbox, _woke) = spawning_app();
    let (started_tx, started) = mpsc::channel();
    let mut releases = Vec::new();
    for _ in 0..SPAWN_THREADS {
        let (work, release) = blocked_work(&started_tx);
        assert!(app.update(move || spawn(work, |()| {})));
        releases.push(release);
    }
    for _ in 0..SPAWN_THREADS {
        started.recv_timeout(WAIT).expect("both run");
    }
    let counter = Counter::default();
    let held = counter.make();
    assert!(app.update(move || spawn(move || drop(held), |()| {})));
    drop(app);
    assert_eq!(
        counter.drops(),
        1,
        "the waiting job was dropped with the app"
    );
    assert_eq!(
        counter.drops_on(thread::current().id()),
        1,
        "on the UI thread"
    );
    releases.into_iter().for_each(|r| r.send(()).unwrap());
    for handle in inbox.pool().take_handles() {
        handle
            .join()
            .expect("the running jobs finish and their threads end");
    }
}

#[test]
fn a_wake_hook_that_panics_in_a_jobs_send_leaves_the_pool_working() {
    let (mut app, inbox) = app_with(ui_inbox);
    let calls = Arc::new(AtomicUsize::new(0));
    let (woke_tx, woke) = mpsc::channel();
    let c = Arc::clone(&calls);
    app.set_wake(Arc::new(move || {
        let n = c.fetch_add(1, Ordering::SeqCst);
        assert!(n != 0, "the first wake panics");
        woke_tx.send(()).ok();
    }));
    let steps = pool_steps(&inbox);
    let results: Rc<RefCell<Vec<u8>>> = Rc::default();
    let r = results.clone();
    assert!(app.update(move || spawn(|| 1, move |v| r.borrow_mut().push(v))));
    // The job's send called the hook, which panicked on the pool thread; the thread lives on.
    wait_for_idle(&steps);
    let r = results.clone();
    assert!(app.update(move || spawn(|| 2, move |v| r.borrow_mut().push(v))));
    assert!(deliver_when_woken(&mut app, &woke));
    assert_eq!(
        *results.borrow(),
        [1, 2],
        "both results arrive, the first was queued once"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

/// Runs `f` in a scope of its own that lives on, as a screen's code runs in the screen's
/// scope, and returns that scope.
fn in_a_screen(app: &mut App, f: impl FnOnce() -> bool + 'static) -> Scope {
    app.update(|| {
        let screen = create_scope(None);
        assert!(screen.run(f), "queued");
        screen
    })
}

#[test]
fn a_spawn_chained_in_done_runs_its_own_done() {
    let (mut app, inbox, woke) = spawning_app();
    let inner = Rc::new(Cell::new(None));
    let i = inner.clone();
    in_a_screen(&mut app, move || {
        spawn(
            || 1,
            move |v| {
                let i = i.clone();
                assert!(spawn(move || v + 1, move |w| i.set(Some(w))), "chained");
            },
        )
    });
    while inner.get().is_none() {
        deliver_when_woken(&mut app, &woke);
    }
    assert_eq!(inner.get(), Some(2), "the chained spawn's done ran");
    assert_eq!(inbox.receiver_count(), 0, "both receivers freed");
}

#[test]
fn a_spawn_chained_in_done_at_the_top_level_runs_its_own_done() {
    let (mut app, _inbox, woke) = spawning_app();
    let inner = Rc::new(Cell::new(None));
    let i = inner.clone();
    assert!(app.update(move || {
        spawn(
            || 1,
            move |v| {
                let i = i.clone();
                assert!(spawn(move || v + 1, move |w| i.set(Some(w))));
            },
        )
    }));
    while inner.get().is_none() {
        deliver_when_woken(&mut app, &woke);
    }
    assert_eq!(inner.get(), Some(2));
}

#[test]
fn an_after_set_in_done_fires() {
    let (mut app, _inbox, woke) = spawning_app();
    let fired = Rc::new(Cell::new(false));
    let f = fired.clone();
    in_a_screen(&mut app, move || {
        spawn(
            || (),
            move |()| {
                after(10.0, move || f.set(true));
            },
        )
    });
    assert!(deliver_when_woken(&mut app, &woke));
    // A timer set outside a frame counts from the next one.
    for n in 1..=4 {
        app.frame(n * 16_000_000);
    }
    assert!(fired.get(), "the timer outlived done");
}

#[test]
fn a_channel_made_in_done_still_receives() {
    let (mut app, _inbox, woke) = spawning_app();
    let made: Rc<RefCell<Option<UiSender<u8>>>> = Rc::default();
    let got = Rc::new(Cell::new(None));
    let (m, g) = (made.clone(), got.clone());
    in_a_screen(&mut app, move || {
        spawn(
            || (),
            move |()| *m.borrow_mut() = Some(ui_channel(move |v| g.set(Some(v)))),
        )
    });
    assert!(deliver_when_woken(&mut app, &woke));
    let tx = made.borrow_mut().take().expect("made in done");
    assert!(!tx.is_closed(), "it outlived done");
    tx.send(9).unwrap();
    assert!(app.deliver_plugin());
    assert_eq!(got.get(), Some(9));
}

#[test]
fn a_result_whose_scope_ends_after_work_drops_at_the_delivery() {
    let (mut app, inbox, woke) = spawning_app();
    let counter = Counter::default();
    let c = counter.clone();
    let ran = Rc::new(Cell::new(false));
    let r = ran.clone();
    let screen = in_a_screen(&mut app, move || {
        spawn(move || c.make(), move |_| r.set(true))
    });
    woke.recv_timeout(WAIT).expect("the result is queued");
    app.update(|| screen.dispose());
    assert_eq!(counter.drops(), 0, "not in the scope's cleanup");
    assert!(!app.deliver_plugin(), "done does not run");
    assert!(!ran.get());
    assert_eq!(
        counter.drops_on(thread::current().id()),
        1,
        "dropped at the delivery, on the UI thread"
    );
    assert_eq!(inbox.receiver_count(), 0);
}

#[test]
fn what_done_makes_to_last_belongs_to_the_scope_that_called_spawn() {
    let (mut app, _inbox, woke) = spawning_app();
    let made: Rc<RefCell<Option<UiSender<u8>>>> = Rc::default();
    let fired = Rc::new(Cell::new(false));
    let (m, f) = (made.clone(), fired.clone());
    let screen = in_a_screen(&mut app, move || {
        spawn(
            || (),
            move |()| {
                *m.borrow_mut() = Some(ui_channel(|_: u8| {}));
                after(10.0, move || f.set(true));
            },
        )
    });
    assert!(deliver_when_woken(&mut app, &woke));
    let tx = made.borrow_mut().take().expect("made in done");
    assert!(!tx.is_closed(), "it outlived done");
    app.update(|| screen.dispose());
    assert!(tx.is_closed(), "it ended with the screen");
    for n in 1..=4 {
        app.frame(n * 16_000_000);
    }
    assert!(!fired.get(), "the timer ended with the screen");
}

#[test]
fn what_done_makes_for_itself_is_freed_in_the_delivery() {
    let (mut app, inbox, woke) = spawning_app();
    let screen = app.update(|| create_scope(None));
    let (nodes, receivers) = (app.live_reactive_nodes(), inbox.receiver_count());
    let cleaned = Rc::new(Cell::new(false));
    let c = cleaned.clone();
    assert!(app.update(move || {
        screen.run(|| {
            spawn(
                || 3,
                move |v| {
                    let mine = signal(v);
                    on_cleanup(move || c.set(true));
                    assert_eq!(mine.get_untracked(), 3);
                },
            )
        })
    }));
    assert!(deliver_when_woken(&mut app, &woke));
    assert!(cleaned.get(), "its cleanup ran when done returned");
    assert_eq!(
        app.live_reactive_nodes(),
        nodes,
        "its signal and scopes freed"
    );
    assert_eq!(inbox.receiver_count(), receivers);
}

#[test]
fn a_done_that_ends_its_own_scope_spawns_nothing_more() {
    let (mut app, inbox, woke) = spawning_app();
    let screen = app.update(|| create_scope(None));
    let again = Rc::new(Cell::new(None));
    let a = again.clone();
    assert!(app.update(move || {
        screen.run(|| {
            spawn(
                || (),
                move |()| {
                    screen.dispose();
                    a.set(Some(spawn(|| (), |()| {})));
                },
            )
        })
    }));
    assert!(deliver_when_woken(&mut app, &woke));
    assert_eq!(again.get(), Some(false), "a spawn under the ended scope");
    assert_eq!(inbox.receiver_count(), 0, "nothing left registered");
}

#[test]
fn a_panicking_done_leaves_the_next_value_to_run_under_its_own_owner() {
    let (mut app, _inbox, woke) = spawning_app();
    let made: Rc<RefCell<Option<UiSender<u8>>>> = Rc::default();
    let m = made.clone();
    let tx: Rc<RefCell<Option<UiSender<u8>>>> = Rc::default();
    let t = tx.clone();
    let screen = in_a_screen(&mut app, move || {
        *t.borrow_mut() = Some(ui_channel(move |_: u8| {
            *m.borrow_mut() = Some(ui_channel(|_: u8| {}));
        }));
        spawn(|| (), |()| panic!("done panics"))
    });
    woke.recv_timeout(WAIT).expect("the result is queued");
    // Queued after the result, so it runs after `done` in the same delivery.
    let tx = tx.borrow_mut().take().expect("made in the screen");
    tx.send(1).unwrap();
    let delivered = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    let payload = delivered.expect_err("done's panic is re-raised");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"done panics"));
    let inner = made.borrow_mut().take().expect("the next value ran");
    assert!(!inner.is_closed(), "it outlived its run");
    app.update(|| screen.dispose());
    assert!(inner.is_closed(), "it ended with the screen");
}

#[test]
fn a_panicking_done_whose_cleanup_panics_does_not_abort_and_the_next_value_runs() {
    let (mut app, _inbox, woke) = spawning_app();
    let (tx, seen) = app.update(recorder::<u8>);
    in_a_screen(&mut app, || {
        spawn(
            || (),
            |()| {
                on_cleanup(|| panic!("the cleanup panics"));
                panic!("done panics");
            },
        )
    });
    woke.recv_timeout(WAIT).expect("the result is queued");
    tx.send(7).unwrap();
    // `done`'s cleanup runs when its receiver's last reference drops: inside the unwind of
    // `done`'s panic, that is a panic while panicking.
    let delivered = catch_unwind(AssertUnwindSafe(|| app.deliver_plugin()));
    let payload = delivered.expect_err("done's panic is re-raised");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"done panics"));
    assert_eq!(
        *seen.borrow(),
        [7],
        "the next value ran in the same delivery"
    );
}

#[test]
fn queued_panics_whose_payloads_panic_on_drop_all_drop_with_the_app() {
    let (mut app, inbox, _woke) = spawning_app();
    let steps = pool_steps(&inbox);
    for _ in 0..2 {
        let work = || -> u8 { std::panic::panic_any(Bomb::new()) };
        assert!(app.update(move || spawn(work, |_| {})));
        // The job sent its result before its thread went idle.
        wait_for_idle(&steps);
    }
    // Dropped one after the other in one unwind, the two payloads would abort the process.
    let dropped = catch_unwind(AssertUnwindSafe(move || drop(app)));
    let payload = dropped.expect_err("the first payload's panic is re-raised");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"the payload's drop panics")
    );
}

#[test]
fn a_queued_panic_dropped_with_the_app_wins_over_a_wake_hook_whose_drop_panics() {
    let (mut app, inbox) = app_with(ui_inbox);
    let held = Bomb::saying("the hook's drop panics");
    app.set_wake(Arc::new(move || {
        let _ = &held;
    }));
    let steps = pool_steps(&inbox);
    let work = || -> u8 { std::panic::panic_any(Bomb::new()) };
    assert!(app.update(move || spawn(work, |_| {})));
    wait_for_idle(&steps);
    let dropped = catch_unwind(AssertUnwindSafe(move || drop(app)));
    let payload = dropped.expect_err("the first panic is re-raised");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"the payload's drop panics"),
        "the queued value's, dropped before the hook"
    );
}

#[test]
fn an_app_dropped_while_a_panic_unwinds_lets_that_panic_go_on() {
    let (mut app, inbox, _woke) = spawning_app();
    let steps = pool_steps(&inbox);
    let work = || -> u8 { std::panic::panic_any(Bomb::nested()) };
    assert!(app.update(move || spawn(work, |_| {})));
    wait_for_idle(&steps);
    // The queued result's payload panics as it drops with the app. Re-raised from the app's
    // drop while this panic unwinds, that panic would abort the process.
    let unwound = catch_unwind(AssertUnwindSafe(move || {
        let _dropped_while_unwinding = app;
        panic!("the panic in flight");
    }));
    let payload = unwound.expect_err("the panic in flight goes on");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"the panic in flight"),
        "the panic already in flight is the first"
    );
}

/// O-8: with no pool thread live and the OS refusing a new one, `spawn` returns false and
/// drops `work` and `done` on the UI thread before it returns, leaving nothing registered.
#[test]
fn spawn_returns_false_when_the_os_refuses_a_thread() {
    let (mut app, inbox, _woke) = spawning_app();
    inbox.pool().refuse_thread_starts();
    let receivers = inbox.receiver_count();
    let counter = Counter::default();
    let (w, d) = (counter.make(), counter.make());
    let queued = app.update(move || spawn(move || drop(w), move |()| drop(d)));
    assert!(!queued, "no thread could start");
    assert_eq!(inbox.pool().live(), 0, "the refused thread is not counted");
    assert_eq!(
        counter.drops(),
        2,
        "work and done dropped before `spawn` returned"
    );
    assert_eq!(
        counter.drops_on(thread::current().id()),
        2,
        "on the UI thread"
    );
    assert_eq!(inbox.receiver_count(), receivers, "nothing registered");
}
