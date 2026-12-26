use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::MAX_FLUSH_ROUNDS;
use crate::{FlushReport, Runtime, create_scope, effect, signal};

mod app_local;
mod inherited;
mod room;

#[test]
fn set_inside_effect_runs_once_more() {
    let rt = Runtime::new();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let n = rt.enter(|| {
        let n = signal(0);
        let s = seen.clone();
        effect(move || {
            let v = n.get();
            s.borrow_mut().push(v);
            // Normalise odd values: a write to a signal this effect reads.
            if v % 2 == 1 {
                n.set(v + 1);
            }
        });
        n
    });
    rt.enter(|| n.set(1));
    let report = rt.flush();
    assert_eq!(
        report,
        FlushReport {
            effects_run: 2,
            capped: false
        }
    );
    assert_eq!(*seen.borrow(), vec![0, 1, 2]);
    assert_eq!(rt.flush(), FlushReport::default());
}

#[test]
fn effect_cycle_is_capped() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0u32));
    let (n, kick) = rt.enter(|| {
        let n = signal(0u32);
        let kick = signal(false);
        let r = runs.clone();
        effect(move || {
            r.set(r.get() + 1);
            if kick.get() {
                // Reads and writes the same signal: re-schedules itself forever.
                n.set(n.get() + 1);
            }
        });
        (n, kick)
    });
    rt.enter(|| kick.set(true));
    let report = rt.flush();
    assert!(report.capped);
    assert_eq!(report.effects_run, MAX_FLUSH_ROUNDS);
    assert_eq!(runs.get(), 1 + MAX_FLUSH_ROUNDS);

    // The rest was dropped: the next flush has nothing to do.
    assert_eq!(rt.flush(), FlushReport::default());

    // The effect still works afterwards (and is capped again, as it still cycles).
    rt.enter(|| kick.set(false));
    assert_eq!(
        rt.flush(),
        FlushReport {
            effects_run: 1,
            capped: false
        }
    );
    let before = rt.enter(|| n.get());
    rt.enter(|| n.set(before));
    assert_eq!(rt.flush().effects_run, 0, "n is no longer read");
}

#[test]
fn capped_effect_behind_a_memo_runs_again_later() {
    let rt = Runtime::new();
    let stop = Rc::new(Cell::new(true));
    let seen = Rc::new(Cell::new(0u32));
    let n = rt.enter(|| {
        let n = signal(0u32);
        let n_plus = crate::memo(move || n.get() + 1);
        let (stop, seen) = (stop.clone(), seen.clone());
        effect(move || {
            let v = n_plus.get();
            seen.set(v);
            if !stop.get() {
                n.set(v);
            }
        });
        n
    });
    stop.set(false);
    rt.enter(|| n.set(1));
    assert!(rt.flush().capped);

    // The cap left the memo dirty and the effect dropped. The effect only depends on the
    // memo, so a later change must still travel through the memo to it.
    stop.set(true);
    rt.enter(|| n.set(100));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(seen.get(), 101);
}

#[test]
fn effects_run_in_creation_order() {
    let rt = Runtime::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    let (a, b) = rt.enter(|| {
        // Free a few low slots, so the later effects get lower arena indices than the first.
        let filler = create_scope(None);
        filler.run(|| {
            signal(0);
            signal(0);
        });
        let a = signal(0);
        let b = signal(0);
        let l = log.clone();
        effect(move || {
            a.get();
            l.borrow_mut().push("first");
        });
        filler.dispose();
        let l = log.clone();
        effect(move || {
            b.get();
            l.borrow_mut().push("second");
        });
        let l = log.clone();
        effect(move || {
            a.get();
            b.get();
            l.borrow_mut().push("third");
        });
        (a, b)
    });
    log.borrow_mut().clear();

    // Mark in reverse creation order: b's dependants first, then a's.
    rt.enter(|| {
        b.set(1);
        a.set(1);
    });
    assert_eq!(rt.flush().effects_run, 3);
    assert_eq!(*log.borrow(), vec!["first", "second", "third"]);
}

#[test]
fn writes_to_an_earlier_effect_run_it_in_the_next_round() {
    let rt = Runtime::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    let (a, b) = rt.enter(|| {
        let a = signal(0);
        let b = signal(0);
        let l = log.clone();
        effect(move || l.borrow_mut().push(("first", a.get())));
        let l = log.clone();
        effect(move || {
            let v = b.get();
            l.borrow_mut().push(("second", v));
            a.set(v);
        });
        (a, b)
    });
    // The second effect's first run wrote `a`; settle that before the real test.
    rt.flush();
    log.borrow_mut().clear();
    rt.enter(|| b.set(5));
    assert_eq!(rt.flush().effects_run, 2);
    assert_eq!(*log.borrow(), vec![("second", 5), ("first", 5)]);
    let _ = a;
}

#[test]
fn flush_inside_an_effect_does_nothing() {
    let rt = Rc::new(Runtime::new());
    let inner_reports = Rc::new(RefCell::new(Vec::new()));
    let n = rt.enter(|| {
        let n = signal(0);
        let rt2 = rt.clone();
        let reports = inner_reports.clone();
        effect(move || {
            if n.get() > 0 {
                reports.borrow_mut().push(rt2.flush());
            }
        });
        n
    });
    rt.enter(|| n.set(1));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(*inner_reports.borrow(), vec![FlushReport::default()]);
}

#[test]
fn nested_enter_of_the_same_runtime_is_allowed() {
    let rt = Runtime::new();
    let v = rt.enter(|| {
        let s = signal(3);
        rt.enter(|| s.get())
    });
    assert_eq!(v, 3);
    // Still entered after the inner enter returned.
    rt.enter(|| rt.enter(|| ()));
}

#[test]
fn a_second_runtime_nests_inside_the_first() {
    let first = Runtime::new();
    let second = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let (a, b) = first.enter(|| {
        let a = signal(1);
        let b = second.enter(|| {
            let b = signal(10);
            let r = runs.clone();
            effect(move || r.set(b.get()));
            b.set(11);
            b
        });
        assert_eq!(a.get(), 1, "the first runtime is current again");
        (a, b)
    });
    assert_eq!(second.flush().effects_run, 1);
    assert_eq!(runs.get(), 11);
    // Entered again below another runtime: the innermost one is current.
    first.enter(|| second.enter(|| first.enter(|| a.set(2))));
    assert_eq!(first.enter(|| a.get()), 2);
    assert_eq!(second.enter(|| b.get()), 11);
}

#[test]
#[should_panic(expected = "framebind-core handle used outside the Runtime that made it")]
fn a_handle_used_in_another_runtime_panics() {
    let first = Runtime::new();
    let second = Runtime::new();
    let a = first.enter(|| signal(1));
    // Slot 0 of the second runtime is alive too: without the check, `a` would read it.
    second.enter(|| {
        signal(99);
        a.get()
    });
}

#[test]
fn a_nested_runtime_is_left_after_a_panic() {
    let first = Runtime::new();
    let second = Runtime::new();
    let a = first.enter(|| signal(1));
    first.enter(|| {
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            second.enter(|| panic!("boom"));
        }));
        assert!(caught.is_err());
        assert_eq!(a.get(), 1, "the first runtime is current again");
    });
}

#[test]
fn disposing_ten_thousand_subscribers_is_linear() {
    const N: usize = 10_000;
    let rt = Runtime::new();
    // One signal read by N effects, each in its own child scope of `parent` (a list's rows).
    let (s, parent, rows) = rt.enter(|| {
        let s = signal(0);
        let parent = create_scope(None);
        let rows: Vec<_> = (0..N)
            .map(|_| {
                let row = create_scope(Some(parent));
                row.run(|| {
                    effect(move || {
                        s.get();
                    })
                });
                row
            })
            .collect();
        (s, parent, rows)
    });
    let live = rt.live_count();

    // A write re-runs every effect, and each forgets and re-reads `s`.
    let before = rt.edge_visits();
    rt.enter(|| s.set(1));
    assert_eq!(rt.flush().effects_run, N as u32);
    let rerun = rt.edge_visits() - before;
    assert_eq!(rt.live_count(), live);

    // Half the rows go one by one (a keyed list removing rows), the rest with the parent.
    let before = rt.edge_visits();
    rt.enter(|| {
        for row in &rows[..N / 2] {
            row.dispose();
        }
        parent.dispose();
    });
    let disposed = rt.edge_visits() - before;

    // A linear walk touches a few entries per node; a `retain` per removal is about N² / 2.
    assert!(rerun <= 4 * N, "{rerun} edge visits to re-run {N} effects");
    assert!(
        disposed <= 8 * N,
        "{disposed} edge visits to dispose {N} rows"
    );
    assert!(rt.enter(|| s.is_alive()));
    assert_eq!(rt.live_count(), 1, "only the signal is left");
    // The signal keeps no stale subscribers: a write runs nothing.
    rt.enter(|| s.set(2));
    assert_eq!(rt.flush().effects_run, 0);
}

#[test]
fn one_effect_reading_ten_thousand_signals_subscribes_linearly() {
    const N: usize = 10_000;
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let before = rt.subscribe_compares();
    let signals = rt.enter(|| {
        let signals: Vec<_> = (0..N).map(|_| signal(0u32)).collect();
        let (r, s) = (runs.clone(), signals.clone());
        effect(move || {
            // Each read twice: the second one must find the first.
            for sig in &s {
                sig.get();
            }
            for sig in &s {
                sig.get();
            }
            r.set(r.get() + 1);
        });
        signals
    });
    let first_run = rt.subscribe_compares() - before;
    assert!(
        first_run <= 4 * 2 * N,
        "{first_run} comparisons for {N} reads"
    );

    // A re-run starts from a clean list and pays the same again, not more.
    let before = rt.subscribe_compares();
    rt.enter(|| signals[N / 2].set(1));
    assert_eq!(rt.flush().effects_run, 1);
    let rerun = rt.subscribe_compares() - before;
    assert!(rerun <= 4 * 2 * N, "{rerun} comparisons for {N} reads");

    // Subscribed once each: a write to any of them runs the effect once.
    rt.enter(|| {
        signals[0].set(1);
        signals[N - 1].set(1);
    });
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(runs.get(), 3);
}

#[test]
fn edges_stay_consistent_through_mixed_removals() {
    // Effects reading several signals in different orders, disposed in an order that moves
    // entries around in every list: each write must still reach exactly the live readers.
    let rt = Runtime::new();
    let runs = Rc::new(RefCell::new(vec![0u32; 6]));
    let (signals, scopes) = rt.enter(|| {
        let signals: Vec<_> = (0..3).map(|_| signal(0u32)).collect();
        let scopes: Vec<_> = (0..6)
            .map(|i| {
                let scope = create_scope(None);
                let (r, sig) = (runs.clone(), signals.clone());
                scope.run(|| {
                    effect(move || {
                        // Effect i reads signal i % 3 first, then the others.
                        for k in 0..3 {
                            sig[(i + k) % 3].get();
                        }
                        r.borrow_mut()[i] += 1;
                    })
                });
                scope
            })
            .collect();
        (signals, scopes)
    });
    rt.enter(|| {
        scopes[1].dispose();
        scopes[4].dispose();
        signals[0].set(1);
    });
    rt.flush();
    assert_eq!(*runs.borrow(), vec![2, 1, 2, 2, 1, 2]);
    rt.enter(|| {
        scopes[0].dispose();
        signals[2].set(1);
    });
    rt.flush();
    assert_eq!(*runs.borrow(), vec![2, 1, 3, 3, 1, 3]);
    rt.enter(|| {
        for scope in &scopes {
            scope.dispose();
        }
        for s in &signals {
            s.set(5);
        }
    });
    assert_eq!(rt.flush().effects_run, 0);
    assert_eq!(rt.live_count(), 3, "only the three signals are left");
}

#[test]
fn many_children_created_and_disposed_keep_the_parent_small() {
    // A long-lived scope whose children come and go (handler calls, list rows): the
    // parent's own bookkeeping must not grow with every child it ever had.
    let rt = Runtime::new();
    let parent = rt.enter(|| create_scope(None));
    let before = rt.edge_visits();
    rt.enter(|| {
        let mut kept = Vec::new();
        for i in 0..10_000 {
            let child = create_scope(Some(parent));
            if i % 100 == 0 {
                kept.push(child);
            } else {
                child.dispose();
            }
        }
        assert_eq!(rt.live_count(), 1 + kept.len());
        let longest = rt.longest_child_list();
        assert!(
            longest <= 2 * kept.len() + 64,
            "a list of {longest} children"
        );
        parent.dispose();
        assert!(kept.iter().all(|c| !c.is_alive()));
    });
    let visits = rt.edge_visits() - before;
    assert!(visits <= 40_000, "{visits} edge visits");
}

#[test]
#[should_panic(expected = "framebind-core reactive API used outside Runtime::enter")]
fn effect_outside_enter_panics() {
    effect(|| ());
}

#[test]
fn enter_is_left_after_a_panic() {
    let rt = Runtime::new();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.enter(|| panic!("boom"));
    }));
    assert!(result.is_err());
    // Another runtime can be entered now, so the first one was left.
    Runtime::new().enter(|| signal(1).get());
}

#[test]
fn values_are_dropped_with_their_scope() {
    let rt = Runtime::new();
    let token = Rc::new(());
    rt.enter(|| {
        let scope = create_scope(None);
        let t = token.clone();
        scope.run(|| {
            signal(t.clone());
            effect(move || {
                let _ = &t;
            });
        });
        assert_eq!(Rc::strong_count(&token), 3);
        scope.dispose();
    });
    assert_eq!(Rc::strong_count(&token), 1);
}

#[test]
fn panicking_effect_does_not_strand_siblings() {
    let rt = Runtime::new();
    let b_runs = Rc::new(Cell::new(0));
    let s = rt.enter(|| {
        let s = signal(0);
        effect(move || assert_ne!(s.get(), 1, "effect A fails on 1"));
        let r = b_runs.clone();
        effect(move || {
            s.get();
            r.set(r.get() + 1);
        });
        s
    });
    rt.enter(|| s.set(1));
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
    assert!(caught.is_err());
    // B already ran in the flush that panicked (siblings keep going).
    assert_eq!(b_runs.get(), 2);
    rt.enter(|| s.set(2));
    assert_eq!(rt.flush().effects_run, 2, "A (kept alive) and B both run");
    assert_eq!(b_runs.get(), 3);
}

#[test]
fn panicking_effect_behind_memos_does_not_strand_siblings() {
    let rt = Runtime::new();
    let seen = Rc::new(Cell::new(0));
    let n = rt.enter(|| {
        let n = signal(0);
        let m1 = crate::memo(move || n.get() + 1);
        let m2 = crate::memo(move || m1.get() + 1);
        effect(move || assert_ne!(m2.get(), 3, "fails when n is 1"));
        let s = seen.clone();
        effect(move || s.set(m2.get()));
        n
    });
    rt.enter(|| n.set(1));
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
    assert!(caught.is_err());
    rt.enter(|| n.set(5));
    assert_eq!(rt.flush().effects_run, 2);
    assert_eq!(seen.get(), 7);
}

#[test]
fn capped_effect_behind_two_memos_runs_again_later() {
    let rt = Runtime::new();
    let stop = Rc::new(Cell::new(true));
    let seen = Rc::new(Cell::new(0u32));
    let n = rt.enter(|| {
        let n = signal(0u32);
        let m1 = crate::memo(move || n.get() + 1);
        let m2 = crate::memo(move || m1.get() + 1);
        let (stop, seen) = (stop.clone(), seen.clone());
        effect(move || {
            let v = m2.get();
            seen.set(v);
            if !stop.get() {
                n.set(v);
            }
        });
        n
    });
    stop.set(false);
    rt.enter(|| n.set(1));
    assert!(rt.flush().capped);

    stop.set(true);
    rt.enter(|| n.set(1000));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(seen.get(), 1002);
}

#[test]
fn capped_is_false_for_a_32_round_chain_through_a_diamond() {
    let rt = Runtime::new();
    let first = rt.enter(|| {
        let chain: Vec<_> = (0..=MAX_FLUSH_ROUNDS).map(|_| signal(0u32)).collect();
        // Effect k copies signal k into signal k + 1: one round per link, 32 rounds.
        for pair in chain.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            effect(move || to.set(from.get()));
        }
        // Queued (Check) by the 31st link through a memo, then re-marked Dirty by the 32nd
        // in the same round: it runs once in round 32 and its second queue entry is clean.
        let last_but_one = chain[chain.len() - 2];
        let last = chain[chain.len() - 1];
        let via_memo = crate::memo(move || last_but_one.get());
        effect(move || {
            via_memo.get();
            last.get();
        });
        chain[0]
    });
    rt.flush();
    rt.enter(|| first.set(1));
    assert_eq!(
        rt.flush(),
        FlushReport {
            effects_run: MAX_FLUSH_ROUNDS + 1,
            capped: false
        }
    );
}

#[test]
fn runtime_drop_lets_value_drops_use_the_runtime() {
    struct Probe {
        other: crate::Signal<u32>,
        seen: Rc<Cell<Option<bool>>>,
    }
    impl Drop for Probe {
        fn drop(&mut self) {
            self.seen.set(Some(self.other.is_alive()));
        }
    }
    let seen = Rc::new(Cell::new(None));
    let rt = Runtime::new();
    rt.enter(|| {
        let other = signal(1);
        signal(Probe {
            other,
            seen: seen.clone(),
        });
    });
    drop(rt);
    assert_eq!(seen.get(), Some(false));
}

#[test]
fn runtime_dropped_inside_another_runtime_uses_its_own_arena() {
    struct Probe {
        other: crate::Signal<u32>,
        seen: Rc<Cell<Option<bool>>>,
    }
    impl Drop for Probe {
        fn drop(&mut self) {
            self.seen.set(Some(self.other.is_alive()));
        }
    }
    let seen = Rc::new(Cell::new(None));
    let a = Runtime::new();
    a.enter(|| {
        // Slot 0 of A.
        let other = signal(1u32);
        signal(Probe {
            other,
            seen: seen.clone(),
        });
    });
    let b = Runtime::new();
    b.enter(|| {
        // Slot 0 of B is alive: a probe that looked in B's arena would say `true`.
        let in_b = signal(2u32);
        drop(a);
        assert!(in_b.is_alive(), "B is current again afterwards");
    });
    assert_eq!(seen.get(), Some(false));
}

#[test]
fn effect_that_always_panics_does_not_starve_its_siblings() {
    let rt = Runtime::new();
    let b_runs = Rc::new(Cell::new(0));
    let s = rt.enter(|| {
        let s = signal(0);
        effect(move || assert_eq!(s.get(), 0, "effect A fails on every write"));
        let r = b_runs.clone();
        effect(move || {
            s.get();
            r.set(r.get() + 1);
        });
        s
    });
    for write in 1..=3 {
        rt.enter(|| s.set(write));
        let flushed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
        assert!(flushed.is_err(), "the panic still reaches the caller");
        assert_eq!(b_runs.get(), 1 + write, "B runs once per write");
    }
    // The flush state was restored before the panic was re-raised.
    assert_eq!(rt.flush(), FlushReport::default());
}

#[test]
fn a_chain_of_changed_memos_marks_linearly() {
    const K: usize = 64;
    let rt = Runtime::new();
    let n = rt.enter(|| {
        let n = signal(0usize);
        let mut last = crate::memo(move || n.get());
        for _ in 1..K {
            let previous = last;
            last = crate::memo(move || previous.get() + 1);
        }
        effect(move || {
            last.get();
        });
        n
    });
    rt.flush();
    let before = rt.mark_visits();
    rt.enter(|| n.set(1));
    assert_eq!(rt.flush().effects_run, 1);
    let visits = rt.mark_visits() - before;
    // The write walks the chain once (K + 1 nodes); each changed memo then marks only its
    // one direct subscriber. Re-walking from every memo would be about K * K / 2.
    assert!(visits <= 3 * K, "{visits} mark visits for a chain of {K}");
}
