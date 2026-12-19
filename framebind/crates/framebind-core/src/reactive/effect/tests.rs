use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::{Runtime, Signal, create_scope, effect, signal};

#[test]
fn effect_runs_on_change_only() {
    let rt = Runtime::new();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (watched, other) = rt.enter(|| {
        let watched = signal(1);
        let other = signal(0);
        let s = seen.clone();
        effect(move || s.borrow_mut().push(watched.get()));
        (watched, other)
    });
    assert_eq!(*seen.borrow(), vec![1]);

    // Nothing changed: nothing runs.
    assert_eq!(rt.flush().effects_run, 0);
    // An unrelated signal changed: nothing runs.
    rt.enter(|| other.set(5));
    assert_eq!(rt.flush().effects_run, 0);
    // Several writes before a flush run the effect once, with the last value.
    rt.enter(|| {
        watched.set(2);
        watched.set(3);
    });
    assert_eq!(*seen.borrow(), vec![1], "effects wait for the flush");
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(*seen.borrow(), vec![1, 3]);
}

#[test]
fn branch_not_taken_is_not_subscribed() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let (flag, a, b) = rt.enter(|| {
        let flag = signal(true);
        let a = signal(0);
        let b = signal(0);
        let r = runs.clone();
        effect(move || {
            r.set(r.get() + 1);
            if flag.get() {
                a.get()
            } else {
                b.get()
            };
        });
        (flag, a, b)
    });
    rt.enter(|| b.set(1));
    assert_eq!(rt.flush().effects_run, 0);
    rt.enter(|| flag.set(false));
    assert_eq!(rt.flush().effects_run, 1);
    rt.enter(|| a.set(1));
    assert_eq!(rt.flush().effects_run, 0);
    rt.enter(|| b.set(2));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(runs.get(), 3);
}

#[test]
fn effect_disposes_what_its_previous_run_created() {
    let rt = Runtime::new();
    let created: Rc<RefCell<Vec<Signal<u32>>>> = Rc::new(RefCell::new(Vec::new()));
    let trigger = rt.enter(|| {
        let trigger = signal(0);
        let c = created.clone();
        effect(move || {
            trigger.get();
            c.borrow_mut().push(signal(7));
        });
        trigger
    });
    rt.enter(|| trigger.set(1));
    rt.flush();
    rt.enter(|| {
        let created = created.borrow();
        assert!(!created[0].is_alive());
        assert!(created[1].is_alive());
    });
}

#[test]
fn effect_may_dispose_its_own_scope() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let (close, scope) = rt.enter(|| {
        let close = signal(false);
        let scope = create_scope(None);
        let r = runs.clone();
        scope.run(|| {
            effect(move || {
                r.set(r.get() + 1);
                if close.get() {
                    scope.dispose();
                }
            })
        });
        (close, scope)
    });
    rt.enter(|| close.set(true));
    assert_eq!(rt.flush().effects_run, 1);
    rt.enter(|| {
        assert!(!scope.is_alive());
        close.set(false);
    });
    assert_eq!(rt.flush().effects_run, 0);
    assert_eq!(runs.get(), 2);
}

#[test]
fn nodes_created_after_their_owner_was_disposed_are_freed_at_once() {
    let rt = Runtime::new();
    let token = Rc::new(());
    let late_signal = Rc::new(Cell::new(None));
    let late_effect_ran = Rc::new(Cell::new(false));
    let close = rt.enter(|| {
        let close = signal(false);
        let scope = create_scope(None);
        let (t, ls, le) = (token.clone(), late_signal.clone(), late_effect_ran.clone());
        scope.run(|| {
            effect(move || {
                if close.get() {
                    scope.dispose();
                    let s = signal(t.clone());
                    ls.set(Some(s.is_alive()));
                    let le = le.clone();
                    effect(move || le.set(true));
                }
            })
        });
        close
    });
    let slots = rt.slot_count();
    rt.enter(|| close.set(true));
    rt.flush();
    assert_eq!(late_signal.get(), Some(false));
    assert!(!late_effect_ran.get());
    assert_eq!(
        Rc::strong_count(&token),
        1,
        "the late signal's value was dropped"
    );
    assert!(rt.slot_count() <= slots + 1);
}

#[test]
fn an_effect_whose_cleanup_panics_runs_again() {
    let rt = Runtime::new();
    let fail = Rc::new(Cell::new(false));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = rt.enter(|| {
        let s = signal(0u32);
        let (fail, seen) = (fail.clone(), seen.clone());
        effect(move || {
            seen.borrow_mut().push(s.get());
            let fail = fail.clone();
            crate::on_cleanup(move || assert!(!fail.get(), "the cleanup fails"));
        });
        s
    });
    fail.set(true);
    rt.enter(|| s.set(1));
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
    assert!(failed.is_err(), "the cleanup's panic is re-raised");
    assert_eq!(*seen.borrow(), [0, 1], "the next round ran the effect");
    fail.set(false);
    rt.enter(|| s.set(2));
    assert_eq!(
        rt.flush().effects_run,
        1,
        "subscribed again to what it read"
    );
    assert_eq!(*seen.borrow(), [0, 1, 2]);
}

#[test]
fn a_cleanup_writing_the_source_reruns_nothing() {
    // No panic: a cleanup that writes what its effect reads runs after the rerun has forgotten
    // the effect's reads, so the write does not queue the effect again.
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0u32));
    let s = rt.enter(|| {
        let s = signal(0u32);
        let runs = runs.clone();
        effect(move || {
            s.get();
            runs.set(runs.get() + 1);
            crate::on_cleanup(move || s.update(|v| *v += 10));
        });
        s
    });
    rt.enter(|| s.set(1));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(
        rt.flush().effects_run,
        0,
        "the cleanup's write queued nothing"
    );
    assert_eq!(runs.get(), 2);
    assert_eq!(
        rt.enter(|| s.get_untracked()),
        11,
        "the rerun read the written value"
    );
}
