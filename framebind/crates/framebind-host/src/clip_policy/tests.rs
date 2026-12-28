use super::{ClipDecision, ClipOwnership, ClipPolicy, SENSITIVE_CLIP_NS};

const SERIAL: u64 = 7;

const COPIED_NS: i64 = 5_000_000_000;

const DEADLINE_NS: i64 = COPIED_NS + SENSITIVE_CLIP_NS;

const OURS: ClipOwnership = ClipOwnership {
    owner: 0x2a,
    sequence: 100,
};

fn copied() -> ClipPolicy {
    let mut policy = ClipPolicy::new();
    policy.copied(SERIAL, true, OURS, COPIED_NS);
    policy
}

#[test]
fn the_clip_time_is_cores_sixty_seconds() {
    assert_eq!(SENSITIVE_CLIP_NS, 60_000_000_000);
}

#[test]
fn a_clip_expires_at_its_deadline() {
    let mut policy = copied();
    assert_eq!(policy.deadline_ns(), Some(DEADLINE_NS));
    assert_eq!(
        policy.expired(DEADLINE_NS - 1, Some(OURS)),
        ClipDecision::Leave,
        "a timer that fires early leaves the clip"
    );
    assert_eq!(policy.deadline_ns(), Some(DEADLINE_NS));
    assert_eq!(policy.expired(DEADLINE_NS, Some(OURS)), ClipDecision::Clear);
    assert!(!policy.is_pending());
    assert_eq!(policy.deadline_ns(), None);
}

#[test]
fn an_expired_clip_another_took_is_left() {
    let later = ClipOwnership {
        sequence: OURS.sequence + 1,
        ..OURS
    };
    let mut policy = copied();
    assert_eq!(
        policy.expired(DEADLINE_NS, Some(later)),
        ClipDecision::Leave
    );
    assert!(!policy.is_pending(), "our clip is gone, so nothing waits");
    assert_eq!(policy.deadline_ns(), None);
}

#[test]
fn the_timer_and_the_request_clear_once() {
    // In both orders. Core's 60 s start before the host's `copied`, so its request can come before
    // the deadline.
    let mut policy = copied();
    assert_eq!(policy.expired(DEADLINE_NS, Some(OURS)), ClipDecision::Clear);
    assert_eq!(
        policy.clear_requested(SERIAL, Some(OURS)),
        ClipDecision::Leave
    );

    let mut policy = copied();
    assert_eq!(
        policy.clear_requested(SERIAL, Some(OURS)),
        ClipDecision::Clear
    );
    assert_eq!(policy.deadline_ns(), None, "no timer is left to arm");
    assert_eq!(policy.expired(DEADLINE_NS, Some(OURS)), ClipDecision::Leave);
}

#[test]
fn a_second_sensitive_copy_moves_the_deadline() {
    let mut policy = copied();
    let second = ClipOwnership {
        sequence: OURS.sequence + 1,
        ..OURS
    };
    let second_ns = COPIED_NS + 10_000_000_000;
    policy.copied(SERIAL + 1, true, second, second_ns);
    assert_eq!(policy.deadline_ns(), Some(second_ns + SENSITIVE_CLIP_NS));
    assert_eq!(
        policy.expired(DEADLINE_NS, Some(second)),
        ClipDecision::Leave,
        "the first copy's timer leaves the second clip"
    );
    assert!(policy.is_pending());
    assert_eq!(
        policy.expired(second_ns + SENSITIVE_CLIP_NS, Some(second)),
        ClipDecision::Clear
    );
}

#[test]
fn no_deadline_with_nothing_pending() {
    let mut policy = ClipPolicy::new();
    assert_eq!(policy.deadline_ns(), None);
    assert_eq!(policy.expired(DEADLINE_NS, Some(OURS)), ClipDecision::Leave);
    policy.copied(SERIAL, false, OURS, COPIED_NS);
    assert_eq!(policy.deadline_ns(), None, "a plain copy has no deadline");
}

#[test]
fn an_unreadable_expiry_waits_without_a_deadline() {
    // No deadline is left, since the timer would fire again at once.
    let mut policy = copied();
    assert_eq!(policy.expired(DEADLINE_NS, None), ClipDecision::Leave);
    assert!(policy.is_pending());
    assert_eq!(policy.deadline_ns(), None);
    assert_eq!(policy.returned(Some(OURS)), ClipDecision::Clear);
}

#[test]
fn a_render_of_our_clip_keeps_it_ours() {
    // Windows' delayed render can change the sequence number.
    let rendered = ClipOwnership {
        sequence: OURS.sequence + 1,
        ..OURS
    };
    let mut policy = copied();
    policy.rendered(rendered);
    assert_eq!(policy.expired(DEADLINE_NS, Some(OURS)), ClipDecision::Leave);

    let mut policy = copied();
    policy.rendered(rendered);
    assert_eq!(
        policy.expired(DEADLINE_NS, Some(rendered)),
        ClipDecision::Clear
    );

    let mut nothing = ClipPolicy::new();
    nothing.rendered(rendered);
    assert!(
        !nothing.is_pending(),
        "a render with nothing pending is no copy"
    );
}

#[test]
fn a_clear_request_for_our_clip_clears_it() {
    let mut policy = copied();
    assert_eq!(
        policy.clear_requested(SERIAL, Some(OURS)),
        ClipDecision::Clear
    );
    assert!(!policy.is_pending(), "the clip is cleared once");
    assert_eq!(policy.exiting(Some(OURS)), ClipDecision::Leave);
}

#[test]
fn a_clip_no_longer_ours_is_left_alone() {
    let other_owner = ClipOwnership {
        owner: 0x99,
        ..OURS
    };
    let next_sequence = ClipOwnership {
        sequence: OURS.sequence + 1,
        ..OURS
    };
    for now in [other_owner, next_sequence] {
        let mut policy = copied();
        assert_eq!(
            policy.clear_requested(SERIAL, Some(now)),
            ClipDecision::Leave
        );
        assert!(!policy.is_pending(), "our clip is gone, so nothing waits");
        assert_eq!(policy.exiting(Some(OURS)), ClipDecision::Leave);
    }
}

#[test]
fn a_request_with_an_old_serial_does_nothing() {
    let mut policy = copied();
    assert_eq!(
        policy.clear_requested(SERIAL - 1, Some(OURS)),
        ClipDecision::Leave
    );
    assert_eq!(
        policy.clear_requested(SERIAL + 1, Some(OURS)),
        ClipDecision::Leave
    );
    assert!(policy.is_pending(), "the clip of `SERIAL` still waits");
    assert_eq!(
        policy.clear_requested(SERIAL, Some(OURS)),
        ClipDecision::Clear
    );
}

#[test]
fn a_clear_request_with_nothing_copied_does_nothing() {
    let mut policy = ClipPolicy::new();
    assert_eq!(
        policy.clear_requested(SERIAL, Some(OURS)),
        ClipDecision::Leave
    );
    assert_eq!(policy.exiting(Some(OURS)), ClipDecision::Leave);
    assert_eq!(policy.returned(Some(OURS)), ClipDecision::Leave);
}

#[test]
fn exit_clears_a_sensitive_clip_still_ours() {
    let mut policy = copied();
    assert_eq!(policy.exiting(Some(OURS)), ClipDecision::Clear);
    assert!(!policy.is_pending());

    let mut taken = copied();
    let later = ClipOwnership {
        sequence: OURS.sequence + 3,
        ..OURS
    };
    assert_eq!(
        taken.exiting(Some(later)),
        ClipDecision::Leave,
        "another app's clip stays at exit"
    );
}

#[test]
fn an_unreadable_clipboard_is_never_cleared_blind() {
    let mut policy = copied();
    assert_eq!(policy.clear_requested(SERIAL, None), ClipDecision::Leave);
    assert!(policy.is_pending(), "the clear waits for a readable owner");
    assert_eq!(policy.exiting(None), ClipDecision::Leave);
    assert_eq!(policy.returned(None), ClipDecision::Leave);
}

#[test]
fn the_return_clears_a_clip_due_while_away() {
    let mut policy = copied();
    assert_eq!(policy.clear_requested(SERIAL, None), ClipDecision::Leave);
    assert_eq!(policy.returned(Some(OURS)), ClipDecision::Clear);
    assert!(!policy.is_pending());
    assert_eq!(policy.returned(Some(OURS)), ClipDecision::Leave, "once");
}

#[test]
fn the_return_leaves_a_clip_not_yet_due() {
    let mut policy = copied();
    assert_eq!(policy.returned(Some(OURS)), ClipDecision::Leave);
    assert!(
        policy.is_pending(),
        "neither the timer nor core's request came"
    );
}

#[test]
fn the_return_leaves_a_due_clip_another_took() {
    let mut policy = copied();
    assert_eq!(policy.clear_requested(SERIAL, None), ClipDecision::Leave);
    let later = ClipOwnership {
        sequence: OURS.sequence + 1,
        ..OURS
    };
    assert_eq!(policy.returned(Some(later)), ClipDecision::Leave);
    assert!(!policy.is_pending(), "our clip is gone, so nothing waits");
}

#[test]
fn a_second_sensitive_copy_replaces_the_first() {
    let mut policy = copied();
    let second = ClipOwnership {
        sequence: OURS.sequence + 1,
        ..OURS
    };
    policy.copied(SERIAL + 1, true, second, COPIED_NS + 1);
    assert_eq!(
        policy.clear_requested(SERIAL, Some(second)),
        ClipDecision::Leave,
        "the first copy's clear leaves the second's clip"
    );
    assert_eq!(
        policy.clear_requested(SERIAL + 1, Some(second)),
        ClipDecision::Clear
    );
}

#[test]
fn a_plain_copy_ends_the_pending_clear() {
    let mut policy = copied();
    let plain = ClipOwnership {
        sequence: OURS.sequence + 1,
        ..OURS
    };
    policy.copied(SERIAL + 1, false, plain, COPIED_NS + 1);
    assert!(!policy.is_pending());
    assert_eq!(
        policy.clear_requested(SERIAL, Some(plain)),
        ClipDecision::Leave
    );
    assert_eq!(policy.exiting(Some(plain)), ClipDecision::Leave);
}

#[test]
fn another_apps_copy_ends_the_pending_clear() {
    let mut policy = copied();
    policy.replaced();
    assert!(!policy.is_pending());
    assert_eq!(policy.deadline_ns(), None);
    // An owner token can be reused.
    assert_eq!(
        policy.clear_requested(SERIAL, Some(OURS)),
        ClipDecision::Leave
    );
    assert_eq!(policy.exiting(Some(OURS)), ClipDecision::Leave);
}
