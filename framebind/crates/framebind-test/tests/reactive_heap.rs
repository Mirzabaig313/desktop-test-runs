//! The heap operations of the reactive graph itself (rule 11): a signal write and the flush that
//! re-runs what read it, with no element tree around them. Every widget that reacts to anything
//! pays these on each change (a slider drag, a resize, a scroll position read). The counting
//! allocator is this binary's global allocator, so it is its own test binary. `framebind-core`
//! forbids `unsafe` and cannot count, so these tests live here.

use framebind_core::{Runtime, Signal, effect, memo, signal};
use framebind_test::heap::{self, CountingAllocator, count};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// A write in place (`Signal::update`) that re-runs one effect reading it: none. The runtime
/// keeps the room of its walk stack, its queue and each reader's lists, so a run that reads
/// what its last run read allocates nothing.
const EFFECT_WRITE_OPS: u64 = 0;

/// The same write with `Signal::set`: none either. The new value takes the old one's place in
/// its box (it was a new box and the old one's free, 2 more, before 2026-12-18).
const EFFECT_SET_OPS: u64 = EFFECT_WRITE_OPS;

/// A write in place that changes a memo, which re-runs the one effect reading it: only the
/// memo's new value, a box of its own (an allocation, and the old value's free).
const MEMO_WRITE_OPS: u64 = 2;

/// A write in place that a memo filters out: the memo recomputes to an equal value (its box and
/// that box's free), and its reader does not run.
const FILTERED_WRITE_OPS: u64 = 2;

/// A `Signal::set` while a `Signal::with` holds the value: the reader keeps the old box, so
/// the set makes a new one (an allocation), and the old box is freed when the reader is done.
const SET_UNDER_WITH_OPS: u64 = 2;

/// A write in place to a signal that nothing reads.
const UNREAD_WRITE_OPS: u64 = 0;

/// How many signals the wide effect reads: past the count up to which the runtime finds a
/// repeated read by a scan, so its reads are indexed by a set too.
const WIDE_READS: usize = 20;

/// A write in place that re-runs an effect reading `WIDE_READS` signals: none, the set of its
/// reads included.
const WIDE_WRITE_OPS: u64 = 0;

/// How many effects read the fanned-out signal.
const FAN_OUT_READERS: usize = 50;

/// A write in place that re-runs `FAN_OUT_READERS` effects: none.
const FAN_OUT_WRITE_OPS: u64 = 0;

/// How many writes in place a handler makes before the one flush.
const WRITES_BEFORE_FLUSH: u32 = 1_000;

/// `WRITES_BEFORE_FLUSH` writes in place to one signal, then the flush that re-runs its one
/// reader once: none. The queue lists an effect once, however many writes reach it.
const MANY_WRITES_OPS: u64 = 0;

/// A write in place whose reader writes a second signal, which re-runs a second effect in the
/// flush's next round: none.
const TWO_ROUNDS_OPS: u64 = 0;

/// A `Signal::set` with the value the signal holds: a signal does not compare, so its reader
/// re-runs, and the write costs what any set costs: none.
const EQUAL_SET_OPS: u64 = EFFECT_SET_OPS;

/// Writes `s` in place and flushes, `times` times, so the lists the write uses reach their
/// size (a first write after the build may grow what a later one reuses).
fn warm(rt: &Runtime, s: Signal<u32>, times: u32) {
    for _ in 0..times {
        write_and_flush(rt, s);
    }
}

/// One write in place and the flush that follows it.
fn write_and_flush(rt: &Runtime, s: Signal<u32>) -> u32 {
    rt.enter(|| s.update(|v| *v += 1));
    rt.flush().effects_run
}

#[test]
fn a_write_that_reruns_an_effect() {
    let rt = Runtime::new();
    let s = rt.enter(|| {
        let s = signal(0u32);
        effect(move || {
            s.get();
        });
        s
    });
    assert!(heap::is_installed(), "the counting allocator counts");
    warm(&rt, s, 3);
    let (runs, ops) = count(|| write_and_flush(&rt, s));
    let (runs_again, again) = count(|| write_and_flush(&rt, s));
    assert_eq!((runs, runs_again), (1, 1), "the effect re-ran each time");
    assert_eq!((ops, again), (EFFECT_WRITE_OPS, EFFECT_WRITE_OPS));
}

#[test]
fn a_set_allocates_nothing() {
    let rt = Runtime::new();
    let s = rt.enter(|| {
        let s = signal(0u32);
        effect(move || {
            s.get();
        });
        s
    });
    warm(&rt, s, 3);
    let (runs, ops) = count(|| {
        rt.enter(|| s.set(100));
        rt.flush().effects_run
    });
    assert_eq!((runs, ops), (1, EFFECT_SET_OPS));
}

#[test]
fn a_write_that_reruns_a_memo_and_reader() {
    let rt = Runtime::new();
    let s = rt.enter(|| {
        let s = signal(0u32);
        let twice = memo(move || s.get() * 2);
        effect(move || {
            twice.get();
        });
        s
    });
    warm(&rt, s, 3);
    let (runs, ops) = count(|| write_and_flush(&rt, s));
    let (runs_again, again) = count(|| write_and_flush(&rt, s));
    assert_eq!((runs, runs_again), (1, 1), "the reader re-ran each time");
    assert_eq!((ops, again), (MEMO_WRITE_OPS, MEMO_WRITE_OPS));
}

#[test]
fn a_write_a_memo_filters_out() {
    let rt = Runtime::new();
    let s = rt.enter(|| {
        let s = signal(0u32);
        let large = memo(move || s.get() > 1_000_000);
        effect(move || {
            large.get();
        });
        s
    });
    warm(&rt, s, 3);
    let (runs, ops) = count(|| write_and_flush(&rt, s));
    assert_eq!(
        (runs, ops),
        (0, FILTERED_WRITE_OPS),
        "the reader did not run"
    );
}

#[test]
fn a_write_nothing_reads() {
    let rt = Runtime::new();
    let s = rt.enter(|| signal(0u32));
    warm(&rt, s, 3);
    let (runs, ops) = count(|| write_and_flush(&rt, s));
    assert_eq!((runs, ops), (0, UNREAD_WRITE_OPS));
}

#[test]
fn a_wide_reader_reruns_at_a_fixed_cost() {
    let rt = Runtime::new();
    let signals = rt.enter(|| {
        let signals: Vec<Signal<u32>> = (0..WIDE_READS).map(|_| signal(0u32)).collect();
        let read = signals.clone();
        effect(move || {
            for s in &read {
                s.get();
            }
        });
        signals
    });
    let s = signals[WIDE_READS / 2];
    warm(&rt, s, 3);
    let (runs, ops) = count(|| write_and_flush(&rt, s));
    let (runs_again, again) = count(|| write_and_flush(&rt, s));
    assert_eq!((runs, runs_again), (1, 1));
    assert_eq!((ops, again), (WIDE_WRITE_OPS, WIDE_WRITE_OPS));
}

#[test]
fn a_fanned_out_write_reruns_every_reader() {
    let rt = Runtime::new();
    let s = rt.enter(|| {
        let s = signal(0u32);
        for _ in 0..FAN_OUT_READERS {
            effect(move || {
                s.get();
            });
        }
        s
    });
    warm(&rt, s, 3);
    let (runs, ops) = count(|| write_and_flush(&rt, s));
    assert_eq!((runs, ops), (FAN_OUT_READERS as u32, FAN_OUT_WRITE_OPS));
}

#[test]
fn many_writes_before_one_flush() {
    let rt = Runtime::new();
    let s = rt.enter(|| {
        let s = signal(0u32);
        effect(move || {
            s.get();
        });
        s
    });
    warm(&rt, s, 3);
    let (runs, ops) = count(|| {
        rt.enter(|| {
            for _ in 0..WRITES_BEFORE_FLUSH {
                s.update(|v| *v += 1);
            }
        });
        rt.flush().effects_run
    });
    assert_eq!((runs, ops), (1, MANY_WRITES_OPS), "the reader ran once");
}

#[test]
fn a_write_that_reaches_a_second_round() {
    let rt = Runtime::new();
    let (s, ran) = rt.enter(|| {
        let s = signal(0u32);
        let t = signal(0u32);
        let ran = signal(0u32);
        // Made first, so it runs in the round after the effect that writes `t`.
        effect(move || {
            let v = t.get();
            ran.update(|r| *r = v);
        });
        effect(move || {
            let v = s.get();
            t.update(|w| *w = v);
        });
        (s, ran)
    });
    warm(&rt, s, 3);
    let (runs, ops) = count(|| write_and_flush(&rt, s));
    assert_eq!((runs, ops), (2, TWO_ROUNDS_OPS));
    assert_eq!(
        rt.enter(|| ran.get_untracked()),
        rt.enter(|| s.get_untracked())
    );
}

#[test]
fn a_write_after_a_panicking_flush() {
    let rt = Runtime::new();
    let (s, boom) = rt.enter(|| {
        let s = signal(0u32);
        let boom = signal(false);
        effect(move || {
            s.get();
        });
        effect(move || {
            if boom.get() {
                panic!("the effect fails once");
            }
        });
        (s, boom)
    });
    warm(&rt, s, 3);
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.enter(|| {
            s.update(|v| *v += 1);
            boom.set(true);
        });
        rt.flush()
    }));
    assert!(failed.is_err(), "the flush re-raised the effect's panic");
    // Straight after the panic, with nothing to grow the lists again first: whatever the
    // unwind left behind shows here.
    let (runs, ops) = count(|| write_and_flush(&rt, s));
    assert_eq!((runs, ops), (1, EFFECT_WRITE_OPS));
}

#[test]
fn an_equal_set_reruns_the_reader() {
    let rt = Runtime::new();
    let s = rt.enter(|| {
        let s = signal(7u32);
        effect(move || {
            s.get();
        });
        s
    });
    rt.enter(|| s.set(7));
    rt.flush();
    let (runs, ops) = count(|| {
        rt.enter(|| s.set(7));
        rt.flush().effects_run
    });
    assert_eq!((runs, ops), (1, EQUAL_SET_OPS));
}

#[test]
fn a_quiet_flush_after_a_busy_one() {
    let rt = Runtime::new();
    let s = rt.enter(|| {
        let s = signal(0u32);
        for _ in 0..FAN_OUT_READERS {
            effect(move || {
                s.get();
            });
        }
        s
    });
    warm(&rt, s, 3);
    // The busy flush leaves the queue's and the walk's room above what a quiet one needs; the
    // quiet one keeps it rather than shrinking it.
    let (runs, ops) = count(|| rt.flush().effects_run);
    assert_eq!((runs, ops), (0, 0));
}

#[test]
fn a_set_under_a_with_makes_a_new_box() {
    let rt = Runtime::new();
    let s = rt.enter(|| {
        let s = signal(0u32);
        effect(move || {
            s.get();
        });
        s
    });
    warm(&rt, s, 3);
    let (runs, ops) = count(|| {
        rt.enter(|| {
            s.with(|old| {
                s.set(old + 1);
                assert_eq!(*old, 3, "the reader keeps the old value");
            });
        });
        rt.flush().effects_run
    });
    assert_eq!((runs, ops), (1, SET_UNDER_WITH_OPS));
}
