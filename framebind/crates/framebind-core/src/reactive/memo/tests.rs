use std::cell::Cell;
use std::rc::Rc;

use crate::{Runtime, effect, memo, signal};

#[test]
fn memo_skips_unchanged_values() {
    let rt = Runtime::new();
    let computed = Rc::new(Cell::new(0));
    let runs = Rc::new(Cell::new(0));
    let n = rt.enter(|| {
        let n = signal(1);
        let c = computed.clone();
        let parity = memo(move || {
            c.set(c.get() + 1);
            n.get() % 2
        });
        let r = runs.clone();
        effect(move || {
            parity.get();
            r.set(r.get() + 1);
        });
        n
    });
    assert_eq!((computed.get(), runs.get()), (1, 1));

    // 1 -> 3 keeps the parity: the memo recomputes, its dependant does not run.
    rt.enter(|| n.set(3));
    assert_eq!(rt.flush().effects_run, 0);
    assert_eq!((computed.get(), runs.get()), (2, 1));

    rt.enter(|| n.set(4));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!((computed.get(), runs.get()), (3, 2));
}

#[test]
fn memo_is_lazy() {
    let rt = Runtime::new();
    let computed = Rc::new(Cell::new(0));
    rt.enter(|| {
        let n = signal(1);
        let c = computed.clone();
        let double = memo(move || {
            c.set(c.get() + 1);
            n.get() * 2
        });
        assert_eq!(computed.get(), 0);
        assert_eq!(double.get(), 2);
        assert_eq!(double.get(), 2);
        assert_eq!(computed.get(), 1);

        n.set(5);
        n.set(6);
        assert_eq!(computed.get(), 1);
        assert_eq!(double.get(), 12);
        assert_eq!(computed.get(), 2);
    });
    // Nothing depends on the memo, so a flush does not recompute it.
    assert_eq!(rt.flush().effects_run, 0);
    assert_eq!(computed.get(), 2);
}

#[test]
fn memo_chain_stops_at_the_first_unchanged_value() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let n = rt.enter(|| {
        let n = signal(1);
        let positive = memo(move || n.get() > 0);
        let label = memo(move || if positive.get() { "+" } else { "-" });
        let r = runs.clone();
        effect(move || {
            label.get();
            r.set(r.get() + 1);
        });
        n
    });
    rt.enter(|| n.set(2));
    assert_eq!(rt.flush().effects_run, 0);
    rt.enter(|| n.set(-1));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(runs.get(), 2);
}

#[test]
fn diamond_runs_the_effect_once() {
    let rt = Runtime::new();
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    let n = rt.enter(|| {
        let n = signal(1);
        let a = memo(move || n.get() + 1);
        let b = memo(move || n.get() * 10);
        let s = seen.clone();
        effect(move || s.borrow_mut().push(a.get() + b.get()));
        n
    });
    rt.enter(|| n.set(2));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(*seen.borrow(), vec![12, 23]);
}

#[test]
#[should_panic(expected = "memo read itself while computing")]
fn memo_reading_itself_panics() {
    let rt = Runtime::new();
    rt.enter(|| {
        let slot: Rc<Cell<Option<crate::Memo<i32>>>> = Rc::new(Cell::new(None));
        let s = slot.clone();
        let m = memo(move || s.get().map_or(0, |m| m.get()));
        slot.set(Some(m));
        m.get();
    });
}

#[test]
fn memo_whose_first_computation_panicked_recomputes_on_next_read() {
    let rt = Runtime::new();
    let fail = Rc::new(Cell::new(true));
    let m = rt.enter(|| {
        let f = fail.clone();
        memo(move || {
            assert!(!f.get(), "first computation fails");
            7
        })
    });
    let first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.enter(|| m.get())));
    assert!(first.is_err());
    fail.set(false);
    assert_eq!(rt.enter(|| m.get()), 7);
}

#[test]
fn panicking_memo_does_not_strand_its_effect() {
    let rt = Runtime::new();
    let seen = Rc::new(Cell::new(0));
    let n = rt.enter(|| {
        let n = signal(0);
        let m = memo(move || {
            let v = n.get();
            assert_ne!(v, 1, "memo fails on 1");
            v * 10
        });
        let s = seen.clone();
        effect(move || s.set(m.get()));
        n
    });
    rt.enter(|| n.set(1));
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
    assert!(caught.is_err());
    rt.enter(|| n.set(2));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(seen.get(), 20);
}

#[test]
fn effect_reading_a_panicking_memo_stays_subscribed_to_it() {
    let rt = Runtime::new();
    let seen = Rc::new(Cell::new(0));
    let (n, s) = rt.enter(|| {
        let n = signal(0);
        let s = signal(0);
        let m = memo(move || {
            let v = n.get();
            assert_ne!(v, 1, "memo fails on 1");
            v * 10
        });
        let seen = seen.clone();
        effect(move || {
            s.get();
            seen.set(m.get());
        });
        (n, s)
    });
    // The effect itself re-runs (s changed) and reads the memo directly, which panics.
    rt.enter(|| {
        n.set(1);
        s.set(1);
    });
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
    assert!(caught.is_err());
    rt.enter(|| n.set(2));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(seen.get(), 20);
}

#[test]
fn memo_reading_a_panicking_memo_stays_subscribed_to_it() {
    let rt = Runtime::new();
    let seen = Rc::new(Cell::new(0));
    let (n, s) = rt.enter(|| {
        let n = signal(0);
        let s = signal(0);
        let m = memo(move || {
            let v = n.get();
            assert_ne!(v, 1, "memo fails on 1");
            v * 10
        });
        let outer = memo(move || {
            s.get();
            m.get() + 1
        });
        let seen = seen.clone();
        effect(move || seen.set(outer.get()));
        (n, s)
    });
    rt.enter(|| {
        n.set(1);
        s.set(1);
    });
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
    assert!(caught.is_err());
    rt.enter(|| n.set(2));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(seen.get(), 21);
}

#[test]
fn try_accessors_on_a_live_memo() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let n = rt.enter(|| {
        let n = signal(2);
        let double = memo(move || n.get() * 2);
        assert_eq!(double.try_get(), Some(4));
        assert_eq!(double.try_with(|v| v + 1), Some(5));
        let r = runs.clone();
        effect(move || {
            double.try_get();
            r.set(r.get() + 1);
        });
        n
    });
    // `try_get` subscribes like `get`.
    rt.enter(|| n.set(3));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(runs.get(), 2);
}

#[test]
fn try_accessors_on_a_disposed_memo_give_none() {
    let rt = Runtime::new();
    rt.enter(|| {
        let scope = crate::create_scope(None);
        let computed = Rc::new(Cell::new(0));
        let c = computed.clone();
        let m = scope.run(|| {
            memo(move || {
                c.set(c.get() + 1);
                7
            })
        });
        scope.dispose();
        assert_eq!(m.try_get(), None);
        assert_eq!(m.try_with(|v| *v), None);
        assert_eq!(computed.get(), 0, "a dead memo never computes");
    });
}

#[test]
fn panicking_eq_leaves_the_memo_dirty() {
    struct Flaky {
        value: u32,
        explode: Rc<Cell<bool>>,
    }
    impl PartialEq for Flaky {
        fn eq(&self, other: &Self) -> bool {
            assert!(!self.explode.get(), "eq fails");
            self.value == other.value
        }
    }
    let rt = Runtime::new();
    let explode = Rc::new(Cell::new(false));
    let (n, m) = rt.enter(|| {
        let n = signal(1);
        let e = explode.clone();
        let m = memo(move || Flaky {
            value: n.get(),
            explode: e.clone(),
        });
        assert_eq!(m.with(|f| f.value), 1);
        (n, m)
    });
    explode.set(true);
    rt.enter(|| n.set(2));
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.enter(|| m.with(|f| f.value))
    }));
    assert!(caught.is_err());
    explode.set(false);
    assert_eq!(
        rt.enter(|| m.with(|f| f.value)),
        2,
        "recomputed, not the stale value"
    );
}

/// A memo of `s` whose cleanup panics while `fail` is set, read by an effect through `depth`
/// further memos (each adds 1); the effect records what it reads.
fn memo_with_failing_cleanup(
    rt: &Runtime,
    fail: &Rc<Cell<bool>>,
    depth: u32,
) -> (crate::Signal<u32>, Rc<std::cell::RefCell<Vec<u32>>>) {
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    let s = rt.enter(|| {
        let s = signal(0u32);
        let fail = fail.clone();
        let mut top = memo(move || {
            let fail = fail.clone();
            crate::on_cleanup(move || assert!(!fail.get(), "the cleanup fails"));
            s.get()
        });
        for _ in 0..depth {
            let below = top;
            top = memo(move || below.get() + 1);
        }
        let out = seen.clone();
        effect(move || out.borrow_mut().push(top.get()));
        s
    });
    (s, seen)
}

#[test]
fn a_memo_whose_cleanup_panics_recomputes() {
    let rt = Runtime::new();
    let fail = Rc::new(Cell::new(false));
    let (s, seen) = memo_with_failing_cleanup(&rt, &fail, 0);
    fail.set(true);
    rt.enter(|| s.set(1));
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
    assert!(failed.is_err(), "the cleanup's panic is re-raised");
    fail.set(false);
    rt.enter(|| s.set(2));
    rt.flush();
    assert_eq!(seen.borrow().last(), Some(&2), "{:?}", seen.borrow());
}

#[test]
fn a_memo_chain_recovers_from_a_cleanup_panic() {
    let rt = Runtime::new();
    let fail = Rc::new(Cell::new(false));
    let (s, seen) = memo_with_failing_cleanup(&rt, &fail, 1);
    fail.set(true);
    rt.enter(|| s.set(1));
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
    assert!(failed.is_err(), "the cleanup's panic is re-raised");
    fail.set(false);
    rt.enter(|| s.set(2));
    rt.flush();
    assert_eq!(seen.borrow().last(), Some(&3), "{:?}", seen.borrow());
}

#[test]
fn a_memo_cleanup_writing_its_source_reruns_once() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0u32));
    let s = rt.enter(|| {
        let s = signal(0u32);
        let m = memo(move || {
            crate::on_cleanup(move || s.update(|v| *v += 10));
            s.get()
        });
        let runs = runs.clone();
        effect(move || {
            m.get();
            runs.set(runs.get() + 1);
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
}
