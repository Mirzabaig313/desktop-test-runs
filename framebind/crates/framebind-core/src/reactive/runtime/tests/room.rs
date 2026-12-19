//! The room the graph keeps between writes and runs, and what bounds it. The heap counts of a
//! write are pinned in `framebind-test`'s `reactive_heap.rs` (core cannot count); these tests
//! read the lists' room itself.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::super::room::{MAX_ROOM_PER_NEED, MIN_KEPT_ROOM};
use crate::{Runtime, create_scope, effect, memo, on_cleanup, signal};

/// The reads of the spike: far past `MIN_KEPT_ROOM` and the queue's and stack's usual sizes.
const SPIKE: usize = 10_000;

/// The most room a list has after it shrank for a use of no more than `MIN_KEPT_ROOM` entries
/// (a set rounds its room up to its table's size, below twice what it is asked for).
const SMALL_ROOM: usize = 4 * MIN_KEPT_ROOM;

#[test]
fn a_spike_of_reads_leaves_no_lasting_room() {
    let rt = Runtime::new();
    let (wide, signals) = rt.enter(|| {
        let wide = signal(false);
        let signals: Vec<_> = (0..SPIKE).map(|_| signal(0u32)).collect();
        let read = signals.clone();
        effect(move || {
            let count = if wide.get() { read.len() } else { 3 };
            for s in &read[..count] {
                s.get();
            }
        });
        (wide, signals)
    });
    rt.enter(|| wide.set(true));
    assert_eq!(rt.flush().effects_run, 1);
    let (sources, set) = rt.largest_reader_room();
    assert!(
        sources >= SPIKE && set >= SPIKE,
        "the wide run needed the room"
    );

    // A run of the same size keeps it: no reallocation from one run to the next.
    rt.enter(|| signals[SPIKE - 1].set(1));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(rt.largest_reader_room(), (sources, set));

    // A small run gives it back at once, though the effect may never run again.
    rt.enter(|| wide.set(false));
    assert_eq!(rt.flush().effects_run, 1);
    let (sources, set) = rt.largest_reader_room();
    assert!(
        sources <= SMALL_ROOM && set <= SMALL_ROOM,
        "{sources} and {set} entries kept after a run of 3 reads"
    );
}

#[test]
fn a_write_spike_leaves_no_lasting_room() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0usize));
    let (s, spike, small) = rt.enter(|| {
        let s = signal(0u32);
        let spike = create_scope(None);
        spike.run(|| {
            // A walk through `SPIKE` memos to one reader, which pulls them all, and `SPIKE`
            // effects queued by one write.
            let memos: Vec<_> = (0..SPIKE)
                .map(|i| memo(move || s.get() + i as u32))
                .collect();
            effect(move || {
                for m in &memos {
                    m.get();
                }
            });
            for _ in 0..SPIKE {
                let r = runs.clone();
                effect(move || {
                    s.get();
                    r.set(r.get() + 1);
                });
            }
        });
        let small = signal(0u32);
        effect(move || {
            small.get();
        });
        (s, spike, small)
    });
    rt.enter(|| s.set(1));
    assert_eq!(rt.flush().effects_run, SPIKE as u32 + 1);
    // The queue and the round trade their lists each round, so one of the two holds the room.
    let [stack, visited, pending, round, pull] = rt.working_room();
    assert!(
        [stack, visited, pending.max(round), pull]
            .iter()
            .all(|&r| r >= SPIKE),
        "every working list needed the room: {:?}",
        rt.working_room()
    );

    rt.enter(|| spike.dispose());
    rt.enter(|| small.set(1));
    assert_eq!(rt.flush().effects_run, 1);
    let room = rt.working_room();
    assert!(
        room.iter().all(|&r| r <= SMALL_ROOM),
        "a small write and flush give the room back: {room:?}"
    );
}

#[test]
fn room_within_the_bound_is_kept() {
    // The rule itself: kept up to `MAX_ROOM_PER_NEED` times the need (counted as at least
    // `MIN_KEPT_ROOM`), and shrunk to twice the need past it.
    use super::super::room::kept_room;
    let least = MIN_KEPT_ROOM * MAX_ROOM_PER_NEED;
    assert_eq!(kept_room(least, 0), None, "a small list never shrinks");
    assert_eq!(kept_room(least + 1, 0), Some(2 * MIN_KEPT_ROOM));
    assert_eq!(kept_room(MAX_ROOM_PER_NEED * 1_000, 1_000), None);
    assert_eq!(kept_room(MAX_ROOM_PER_NEED * 1_000 + 1, 1_000), Some(2_000));
    assert_eq!(kept_room(usize::MAX, usize::MAX), None);
}

#[test]
fn disposed_queued_effects_do_not_pile_up() {
    const ROWS: usize = 100;
    const CYCLES: usize = 100;
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0usize));
    let s = rt.enter(|| signal(0u32));
    for _ in 0..CYCLES {
        rt.enter(|| {
            let rows = create_scope(None);
            rows.run(|| {
                for _ in 0..ROWS {
                    let r = runs.clone();
                    effect(move || {
                        s.get();
                        r.set(r.get() + 1);
                    });
                }
            });
            // Queued by the write, then disposed before any flush.
            s.update(|v| *v += 1);
            rows.dispose();
        });
        assert!(
            rt.queue_len() <= ROWS,
            "{} entries queued after rows that are gone",
            rt.queue_len()
        );
    }
    assert!(rt.queue_len() <= MIN_KEPT_ROOM);
    let made = runs.get();
    assert_eq!(rt.flush().effects_run, 0, "no disposed effect runs");
    assert_eq!(runs.get(), made);
}

#[test]
fn an_effect_disposed_mid_round_does_not_run() {
    let rt = Runtime::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    let s = rt.enter(|| {
        let s = signal(0u32);
        let later = create_scope(None);
        let l = log.clone();
        // Made first, so it runs first in the round, and disposes the other one's scope.
        effect(move || {
            if s.get() > 0 {
                later.dispose();
            }
            l.borrow_mut().push("first");
        });
        let l = log.clone();
        later.run(|| {
            effect(move || {
                s.get();
                l.borrow_mut().push("second");
            });
        });
        s
    });
    log.borrow_mut().clear();
    rt.enter(|| s.set(1));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(*log.borrow(), vec!["first"]);
}

#[test]
fn a_stale_entry_never_runs_a_reused_slot() {
    let rt = Runtime::new();
    let runs = Rc::new(Cell::new(0u32));
    let s = rt.enter(|| {
        let s = signal(0u32);
        let gone = create_scope(None);
        gone.run(|| {
            effect(move || {
                s.get();
            })
        });
        // Queued, then disposed: its entry stays in the queue, dead.
        s.set(1);
        gone.dispose();
        // Made in the freed slots, read by nothing the write reached.
        let r = runs.clone();
        effect(move || r.set(r.get() + 1));
        s
    });
    assert_eq!(runs.get(), 1, "the new effect ran once, when it was made");
    assert_eq!(rt.flush().effects_run, 0);
    assert_eq!(runs.get(), 1, "the stale entry did not run it");
    let _ = s;
}

#[test]
fn a_panicking_pull_leaves_no_copies() {
    let rt = Runtime::new();
    let seen = Rc::new(Cell::new(0u32));
    let s = rt.enter(|| {
        let s = signal(0u32);
        let first = memo(move || {
            let v = s.get();
            assert!(v != 1, "the memo fails at 1");
            v
        });
        let second = memo(move || first.get() + 1);
        let out = seen.clone();
        // Reads `second` only, so a write of `s` leaves it `Check`, and the flush pulls.
        effect(move || out.set(second.get()));
        s
    });
    rt.enter(|| s.set(1));
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
    assert!(failed.is_err(), "the memo's panic is re-raised");
    assert_eq!(rt.pull_len(), 0, "the unwound pulls dropped their copies");
    rt.enter(|| s.set(2));
    assert_eq!(rt.flush().effects_run, 1);
    assert_eq!(seen.get(), 3, "the reader recovers");
}

#[test]
fn a_panicking_cleanup_keeps_room_and_reruns() {
    let rt = Runtime::new();
    let fail = Rc::new(Cell::new(false));
    let runs = Rc::new(Cell::new(0u32));
    let s = rt.enter(|| {
        let s = signal(0u32);
        let (fail, runs) = (fail.clone(), runs.clone());
        effect(move || {
            s.get();
            runs.set(runs.get() + 1);
            let fail = fail.clone();
            on_cleanup(move || assert!(!fail.get(), "the cleanup fails"));
        });
        s
    });
    assert_eq!(
        rt.effect_owned_rooms(),
        [4],
        "the first run's scope is listed"
    );
    fail.set(true);
    rt.enter(|| s.set(1));
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.flush()));
    assert!(failed.is_err(), "the cleanup's panic is re-raised");
    // The failed rerun queued the effect again, so the flush's next round ran it, into the list
    // whose room came back on unwind.
    assert_eq!(runs.get(), 2, "the effect ran in the next round");
    assert_eq!(rt.effect_owned_rooms(), [4], "the list kept its room");
    fail.set(false);
    rt.enter(|| s.set(2));
    assert_eq!(rt.flush().effects_run, 1, "it reads `s` again");
    assert_eq!(runs.get(), 3);
}
