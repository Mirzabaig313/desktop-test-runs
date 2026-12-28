//! The heap operations of the reactive graph alone: a signal write and the flush that reruns its
//! readers.

use framebind_core::{Runtime, Signal, effect, memo, signal};
use framebind_test::heap::{self, CountingAllocator, count};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// A `Signal::update` that reruns one effect. The runtime keeps the room of its lists, so a run
/// that reads what the last one read allocates nothing.
const EFFECT_WRITE_OPS: u64 = 0;

/// The same with `Signal::set`, which puts the new value in the old one's box.
const EFFECT_SET_OPS: u64 = EFFECT_WRITE_OPS;

/// A write that changes a memo: the memo's new value is a new box, and the old one is freed.
const MEMO_WRITE_OPS: u64 = 2;

/// A write that a memo recomputes to an equal value for. Its reader does not run.
const FILTERED_WRITE_OPS: u64 = 2;

/// A `Signal::set` inside a `Signal::with` of the same signal. The reader keeps the old box, so the
/// set makes a new one.
const SET_UNDER_WITH_OPS: u64 = 2;

const UNREAD_WRITE_OPS: u64 = 0;

/// Enough reads that the runtime finds a repeated one with a set instead of a scan.
const WIDE_READS: usize = 20;

const WIDE_WRITE_OPS: u64 = 0;

const FAN_OUT_READERS: usize = 50;

const FAN_OUT_WRITE_OPS: u64 = 0;

const WRITES_BEFORE_FLUSH: u32 = 1_000;

/// The flush lists an effect once, however many writes reach it.
const MANY_WRITES_OPS: u64 = 0;

/// A write whose reader writes a second signal, which reruns another effect in the next round of
/// the flush.
const TWO_ROUNDS_OPS: u64 = 0;

/// A signal does not compare values, so an equal one reruns the reader too.
const EQUAL_SET_OPS: u64 = EFFECT_SET_OPS;

/// A signal that holds `start`, read by `readers` effects.
fn signal_with_readers(rt: &Runtime, start: u32, readers: usize) -> Signal<u32> {
    rt.enter(|| {
        let s = signal(start);
        for _ in 0..readers {
            effect(move || {
                s.get();
            });
        }
        s
    })
}

/// Writes and flushes a few times, so the lists that are kept reach their size.
fn warm(rt: &Runtime, s: Signal<u32>, times: u32) {
    for _ in 0..times {
        write_and_flush(rt, s);
    }
}

/// Returns how many effects ran.
fn write_and_flush(rt: &Runtime, s: Signal<u32>) -> u32 {
    rt.enter(|| s.update(|v| *v += 1));
    rt.flush().effects_run
}

#[test]
fn a_write_that_reruns_an_effect() {
    let rt = Runtime::new();
    let s = signal_with_readers(&rt, 0, 1);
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
    let s = signal_with_readers(&rt, 0, 1);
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
    let s = signal_with_readers(&rt, 0, FAN_OUT_READERS);
    warm(&rt, s, 3);
    let (runs, ops) = count(|| write_and_flush(&rt, s));
    assert_eq!((runs, ops), (FAN_OUT_READERS as u32, FAN_OUT_WRITE_OPS));
}

#[test]
fn many_writes_before_one_flush() {
    let rt = Runtime::new();
    let s = signal_with_readers(&rt, 0, 1);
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
    // No write in between that could repair what the panic left behind.
    let (runs, ops) = count(|| write_and_flush(&rt, s));
    assert_eq!((runs, ops), (1, EFFECT_WRITE_OPS));
}

#[test]
fn an_equal_set_reruns_the_reader() {
    let rt = Runtime::new();
    let s = signal_with_readers(&rt, 7, 1);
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
    let s = signal_with_readers(&rt, 0, FAN_OUT_READERS);
    warm(&rt, s, 3);
    // The busy flush leaves more room than a quiet one needs, and the quiet one keeps it.
    let (runs, ops) = count(|| rt.flush().effects_run);
    assert_eq!((runs, ops), (0, 0));
}

#[test]
fn a_set_under_a_with_makes_a_new_box() {
    let rt = Runtime::new();
    let s = signal_with_readers(&rt, 0, 1);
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
