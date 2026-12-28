use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use super::{CloseHold, on_window_close};
use crate::test_support::painter;
use crate::{App, BuildCx, create_scope, spawn};

/// Far more than any of these takes.
const LONG: Duration = Duration::from_secs(60);

fn app(build: impl FnOnce() + 'static) -> App {
    App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            build();
            cx.element()
        }
    })
}

#[test]
fn the_handlers_run_once_in_order() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (one, two) = (Rc::clone(&log), Rc::clone(&log));
    let mut app = app(move || {
        on_window_close(move |_| {
            one.borrow_mut().push(1);
            // Too late: the close has begun.
            on_window_close(|_| panic!("it does not run"));
        });
        on_window_close(move |_| two.borrow_mut().push(2));
    });
    assert!(log.borrow().is_empty());
    app.window_closes();
    app.window_closes();
    assert_eq!(*log.borrow(), [1, 2]);
}

#[test]
fn a_handler_goes_with_its_scope() {
    let ran = Rc::new(Cell::new(0));
    let count = Rc::clone(&ran);
    let mut app = app(move || {
        let (gone, last) = (create_scope(None), create_scope(None));
        let first = Rc::clone(&count);
        gone.run(|| on_window_close(move |_| first.set(first.get() + 1)));
        gone.dispose();
        // This one ends the scope of the handler behind it.
        let second = Rc::clone(&count);
        on_window_close(move |_| {
            second.set(second.get() + 10);
            last.dispose();
        });
        last.run(|| on_window_close(move |_| count.set(count.get() + 100)));
    });
    app.window_closes();
    assert_eq!(ran.get(), 10);
}

#[test]
fn the_close_waits_for_a_hold_on_another_thread() {
    let is_saved = Arc::new(AtomicBool::new(false));
    let saved = Arc::clone(&is_saved);
    let (closing, begun) = channel();
    let mut app = app(move || {
        on_window_close(move |hold| {
            thread::spawn(move || {
                begun.recv().expect("the close has begun");
                saved.store(true, Ordering::SeqCst);
                drop(hold);
            });
        });
        // Runs behind the other handler, so the save cannot be done before the wait.
        on_window_close(move |_| closing.send(()).expect("the thread waits"));
    });
    app.window_closes_within(LONG);
    assert!(is_saved.load(Ordering::SeqCst));
}

/// A save in steps: each result comes back to the UI thread, which starts the next step.
#[test]
fn results_arrive_while_the_window_waits() {
    fn step(done: Rc<Cell<u32>>, hold: CloseHold) {
        let is_queued = spawn(
            || {},
            move |()| {
                done.set(done.get() + 1);
                if done.get() < 3 {
                    step(done, hold);
                } else {
                    drop(hold);
                }
            },
        );
        assert!(is_queued);
    }
    let done = Rc::new(Cell::new(0));
    let steps = Rc::clone(&done);
    let mut app = app(move || on_window_close(move |hold| step(steps, hold)));
    app.window_closes_within(LONG);
    assert_eq!(done.get(), 3);
}

#[test]
fn a_hold_that_stays_ends_at_the_limit() {
    let kept = Rc::new(RefCell::new(None));
    let keeps = Rc::clone(&kept);
    let mut app = app(move || on_window_close(move |hold| *keeps.borrow_mut() = Some(hold)));
    let bound = Duration::from_millis(30);
    let start = Instant::now();
    app.window_closes_within(bound);
    assert!(start.elapsed() >= bound);
    assert!(kept.borrow().is_some(), "the hold is still there");
}

#[test]
fn a_panic_goes_on_after_the_other_handlers_and_the_wait() {
    let is_saved = Arc::new(AtomicBool::new(false));
    let saved = Arc::clone(&is_saved);
    let mut app = app(move || {
        on_window_close(|_| panic!("the first handler"));
        on_window_close(move |hold| {
            thread::spawn(move || {
                saved.store(true, Ordering::SeqCst);
                drop(hold);
            });
        });
    });
    let closed = catch_unwind(AssertUnwindSafe(|| app.window_closes_within(LONG)));
    let panic = closed.expect_err("the panic goes on");
    assert_eq!(panic.downcast_ref(), Some(&"the first handler"));
    assert!(is_saved.load(Ordering::SeqCst));
}
