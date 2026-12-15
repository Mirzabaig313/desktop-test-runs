use framebind_core::AccessibilityChange;

use super::*;
use crate::testing::heap;

const MS: i64 = 1_000_000;
const INTERVAL_NS: i64 = DEFAULT_INTERVAL_MS * MS;

/// A pacing that a service has asked a tree of, so it is active.
fn active() -> Pacing {
    let mut pacing = Pacing::default();
    pacing.tree_built();
    pacing
}

/// A queued batch that is not `Debug`, so a test sees that the queue never prints one.
struct Opaque;

#[test]
fn the_interval_starts_at_the_default() {
    let pacing = Pacing::default();
    assert_eq!(pacing.interval_ns(), INTERVAL_NS);
    assert_eq!(pacing.trees_built(), 0);
    assert!(!pacing.is_active());
}

#[test]
fn an_out_of_bound_interval_becomes_the_default() {
    let mut pacing = Pacing::default();
    pacing.set_interval_ms(50);
    assert_eq!(pacing.interval_ns(), 50 * MS);
    pacing.set_interval_ms(0);
    assert_eq!(pacing.interval_ns(), 0, "no throttling");
    pacing.set_interval_ms(MAX_INTERVAL_MS);
    assert_eq!(
        pacing.interval_ns(),
        MAX_INTERVAL_MS * MS,
        "the bound is in"
    );
    for bad in [-1, MAX_INTERVAL_MS + 1, i64::MAX, i64::MIN] {
        pacing.set_interval_ms(50);
        pacing.set_interval_ms(bad);
        assert_eq!(
            pacing.interval_ns(),
            INTERVAL_NS,
            "{bad} ms becomes the default"
        );
    }
}

#[test]
fn a_built_tree_counts_and_activates() {
    let mut pacing = Pacing::default();
    pacing.tree_built();
    pacing.tree_built();
    assert_eq!(pacing.trees_built(), 2);
    assert!(pacing.is_active());
}

#[test]
fn no_change_sends_nothing() {
    let mut pacing = active();
    pacing.sent(Some(0));
    for now in [None, Some(0), Some(10 * INTERVAL_NS)] {
        assert!(!pacing.should_send(AccessibilityChange::None, now));
        assert!(!Pacing::default().should_send(AccessibilityChange::None, now));
    }
}

#[test]
fn an_urgent_change_never_waits() {
    let mut pacing = active();
    pacing.sent(Some(0));
    assert!(pacing.should_send(AccessibilityChange::Urgent, Some(0)));
    assert!(pacing.should_send(AccessibilityChange::Urgent, None));
}

#[test]
fn a_routine_change_waits_one_interval() {
    let mut pacing = active();
    pacing.sent(Some(7 * INTERVAL_NS));
    let last = 7 * INTERVAL_NS;
    assert!(!pacing.should_send(AccessibilityChange::Routine, Some(last)));
    assert!(!pacing.should_send(AccessibilityChange::Routine, Some(last + INTERVAL_NS - 1)));
    assert!(pacing.should_send(AccessibilityChange::Routine, Some(last + INTERVAL_NS)));
}

#[test]
fn a_first_routine_change_goes_at_once() {
    let pacing = active();
    assert!(pacing.should_send(AccessibilityChange::Routine, Some(0)));
}

#[test]
fn an_inactive_pacing_holds_nothing_back() {
    let mut pacing = Pacing::default();
    pacing.sent(Some(5));
    assert!(pacing.should_send(AccessibilityChange::Routine, Some(5)));
    assert_eq!(pacing.deadline_ns(AccessibilityChange::Routine), None);
}

#[test]
fn a_send_while_inactive_is_not_noted() {
    let mut pacing = Pacing::default();
    pacing.sent(Some(5));
    pacing.tree_built();
    assert!(pacing.should_send(AccessibilityChange::Routine, Some(5)));
    assert_eq!(pacing.deadline_ns(AccessibilityChange::Routine), None);
}

#[test]
fn no_clock_sends_at_once() {
    let mut pacing = active();
    pacing.sent(Some(5));
    assert!(pacing.should_send(AccessibilityChange::Routine, None));
}

#[test]
fn a_clock_that_went_back_starts_afresh() {
    let mut pacing = active();
    pacing.sent(Some(9 * INTERVAL_NS));
    assert!(pacing.should_send(AccessibilityChange::Routine, Some(9 * INTERVAL_NS - 1)));
}

#[test]
fn a_zero_interval_sends_every_change() {
    let mut pacing = active();
    pacing.set_interval_ms(0);
    pacing.sent(Some(5));
    assert!(pacing.should_send(AccessibilityChange::Routine, Some(5)));
}

#[test]
fn a_send_without_a_clock_is_not_noted() {
    let mut pacing = active();
    pacing.sent(None);
    assert_eq!(pacing.deadline_ns(AccessibilityChange::Routine), None);
}

#[test]
fn the_deadline_is_an_interval_after_the_send() {
    let mut pacing = active();
    pacing.sent(Some(5));
    assert_eq!(
        pacing.deadline_ns(AccessibilityChange::Routine),
        Some(5 + INTERVAL_NS)
    );
}

#[test]
fn only_a_held_routine_change_has_a_deadline() {
    let mut pacing = active();
    assert_eq!(
        pacing.deadline_ns(AccessibilityChange::Routine),
        None,
        "nothing was sent yet"
    );
    pacing.sent(Some(5));
    assert_eq!(pacing.deadline_ns(AccessibilityChange::None), None);
    assert_eq!(pacing.deadline_ns(AccessibilityChange::Urgent), None);
}

#[test]
fn a_late_deadline_saturates() {
    let mut pacing = active();
    pacing.sent(Some(i64::MAX));
    assert_eq!(
        pacing.deadline_ns(AccessibilityChange::Routine),
        Some(i64::MAX)
    );
}

#[test]
fn forgetting_the_tree_keeps_count_and_interval() {
    let mut pacing = active();
    pacing.set_interval_ms(50);
    pacing.sent(Some(5));
    pacing.forget_tree();
    assert!(!pacing.is_active());
    assert_eq!(pacing.trees_built(), 1);
    assert_eq!(pacing.interval_ns(), 50 * MS);
    assert_eq!(pacing.deadline_ns(AccessibilityChange::Routine), None);
    pacing.tree_built();
    assert_eq!(
        pacing.deadline_ns(AccessibilityChange::Routine),
        None,
        "the last send is forgotten"
    );
}

/// Rule 11: the per-frame questions and the notes after a send touch no heap.
#[test]
fn a_paced_frame_allocates_nothing() {
    let mut pacing = active();
    let mut answers = 0;
    let ops = heap::ops_here(|| {
        for n in 0..100 {
            pacing.sent(Some(n));
            answers += usize::from(pacing.should_send(AccessibilityChange::Routine, Some(n)));
            answers += usize::from(pacing.deadline_ns(AccessibilityChange::Routine).is_some());
            pacing.tree_built();
        }
    });
    assert_eq!(ops, 0);
    assert_eq!(answers, 100, "each frame owes a deadline and sends nothing");
}

#[test]
fn pending_events_are_bounded() {
    let mut pending = PendingEvents::default();
    for n in 0..MAX_PENDING + 5 {
        pending.push(n);
    }
    assert_eq!(pending.len(), MAX_PENDING);
    let taken = pending.take();
    assert_eq!(taken.first(), Some(&5), "the oldest five went");
    assert_eq!(taken.last(), Some(&(MAX_PENDING + 4)));
}

#[test]
fn events_come_out_oldest_first_and_once() {
    let mut pending = PendingEvents::default();
    assert!(pending.is_empty());
    for n in [1, 2, 3] {
        pending.push(n);
    }
    assert_eq!(pending.take(), vec![1, 2, 3]);
    assert!(pending.take().is_empty(), "taken once");
    assert!(pending.is_empty());
}

/// Rule 11: at the bound a push drops the oldest and reuses its room, and an empty take costs
/// nothing; a take of events is the one `Vec` that carries them out.
#[test]
fn a_full_queue_allocates_nothing() {
    let mut pending = PendingEvents::default();
    for n in 0..MAX_PENDING {
        pending.push(n);
    }
    let ops = heap::ops_here(|| {
        for n in 0..100 {
            pending.push(n);
        }
    });
    assert_eq!(ops, 0, "pushes at the bound");
    drop(pending.take());
    let mut taken = Vec::new();
    let ops = heap::ops_here(|| taken = pending.take());
    assert_eq!(ops, 0, "an empty take");
    assert!(taken.is_empty());
    pending.push(1);
    let ops = heap::ops_here(|| taken = pending.take());
    assert_eq!(ops, 1, "the Vec of one take");
    assert_eq!(taken, vec![1]);
}

#[test]
fn debug_prints_the_count_alone() {
    let mut pending = PendingEvents::default();
    pending.push(Opaque);
    pending.push(Opaque);
    assert_eq!(format!("{pending:?}"), "PendingEvents { len: 2 }");
}
