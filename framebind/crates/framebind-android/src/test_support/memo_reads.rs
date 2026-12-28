//! Reading an up-to-date memo touches no heap. Tested here because `framebind-core` forbids
//! `unsafe` and cannot install a counting allocator.

use super::heap;
use framebind_core::{Memo, Runtime, Signal, memo, signal, untrack};

/// Heap operations of an untracked read of `m` and of a tracked one with no observer.
fn read_ops(m: Memo<i32>) -> (u64, u64) {
    let untracked = heap::ops_here(|| {
        untrack(|| m.try_get());
    });
    let tracked = heap::ops_here(|| {
        m.get();
    });
    (untracked, tracked)
}

/// Read once, so it is up to date.
fn sum_of(a: Signal<i32>, b: Signal<i32>) -> Memo<i32> {
    let m = memo(move || a.get() + b.get());
    assert_eq!(m.get(), a.get_untracked() + b.get_untracked());
    m
}

#[test]
fn reading_an_up_to_date_memo_touches_no_heap() {
    let rt = Runtime::new();
    rt.enter(|| {
        let (a, b) = (signal(1), signal(2));
        let m = sum_of(a, b);
        assert_eq!(read_ops(m), (0, 0), "(untracked, tracked) heap operations");
    });
}

#[test]
fn reading_a_chain_of_up_to_date_memos_touches_no_heap() {
    let rt = Runtime::new();
    rt.enter(|| {
        let (a, b, c) = (signal(1), signal(2), signal(3));
        let first = sum_of(a, b);
        let second = memo(move || first.get() * 2 + c.get());
        let third = memo(move || second.get() + first.get());
        assert_eq!(third.get(), 12);
        assert_eq!(read_ops(third), (0, 0), "the chain, up to date");
        a.set(5);
        let after_change = heap::ops_here(|| assert_eq!(untrack(|| third.get()), 24));
        assert_eq!(
            read_ops(third),
            (0, 0),
            "the read after the one that followed a change ({after_change} heap operations)"
        );
    });
}
