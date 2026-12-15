//! Reading a memo that is up to date touches no heap: `framebind-core`'s reactive runtime,
//! counted here because this test binary has the counting allocator ([`super::heap`]) and
//! `framebind-core`, which forbids `unsafe`, cannot install one.

use super::heap;
use framebind_core::{Memo, Runtime, Signal, memo, signal, untrack};

/// Heap operations of reading `m` untracked (as dispatch reads an enabled value) and tracked
/// with no observer, on this thread.
fn read_ops(m: Memo<i32>) -> (u64, u64) {
    let untracked = heap::ops_here(|| {
        untrack(|| m.try_get());
    });
    let tracked = heap::ops_here(|| {
        m.get();
    });
    (untracked, tracked)
}

/// A memo of two signals, read once so it is up to date.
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

/// Three memos in a chain, the last reading the two before it, all up to date: none of the
/// reads touches the heap. After an input changes, the first read brings the chain up to date
/// (it may allocate: the memos run their functions again, and the ones marked to check walk a
/// copy of their sources); the read after it touches the heap no more.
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
