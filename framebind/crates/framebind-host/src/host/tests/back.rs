//! Back tests: the JNI values, a back with nothing to pop, and a back gesture over a press.

use super::*;

#[test]
fn back_events_map_from_jni_values_with_validation() {
    let started = |edge| Some(BackEvent::Started { edge });
    assert_eq!(
        back_event(BACK_STARTED, f32::NAN, EDGE_LEFT),
        started(BackEdge::Left),
        "a start carries no fraction"
    );
    assert_eq!(
        back_event(BACK_STARTED, 0.0, EDGE_RIGHT),
        started(BackEdge::Right)
    );
    assert_eq!(
        back_event(BACK_STARTED, 0.0, EDGE_NONE),
        started(BackEdge::None)
    );
    for unknown in [-1, 3, 99, i32::MIN, i32::MAX] {
        assert_eq!(
            back_event(BACK_STARTED, 0.0, unknown),
            started(BackEdge::None),
            "edge {unknown} is neutral"
        );
    }
    for (fraction, want) in [
        (0.25, 0.25),
        (0.0, 0.0),
        (1.0, 1.0),
        (1.5, 1.0),
        (-0.5, 0.0),
    ] {
        assert_eq!(
            back_event(BACK_PROGRESS, fraction, EDGE_LEFT),
            Some(BackEvent::Progress { fraction: want }),
            "{fraction}"
        );
    }
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(back_event(BACK_PROGRESS, bad, EDGE_LEFT), None, "{bad}");
    }
    assert_eq!(
        back_event(BACK_CANCELLED, 7.0, EDGE_LEFT),
        Some(BackEvent::Cancelled)
    );
    assert_eq!(
        back_event(BACK_INVOKED, f32::NAN, 42),
        Some(BackEvent::Invoked)
    );
    for kind in [-1, 4, 99, i32::MIN, i32::MAX] {
        assert_eq!(back_event(kind, 0.5, EDGE_LEFT), None, "{kind}");
    }
}

#[test]
fn back_with_nothing_to_pop_is_the_platforms() {
    let (mut host, probe, _) = attached();
    draw(&mut host, &probe, 0);
    assert!(!host.can_go_back(), "the gallery has no screens to pop");
    for (kind, fraction) in [
        (BACK_STARTED, 0.0),
        (BACK_PROGRESS, 0.5),
        (BACK_PROGRESS, f32::NAN),
        (BACK_CANCELLED, 0.0),
        (BACK_INVOKED, 0.0),
        (42, 0.0),
    ] {
        assert!(!host.back(kind, fraction, EDGE_LEFT), "{kind} {fraction}");
    }
    assert!(!host.frame(FRAME_NS), "nothing changed");
}

#[test]
fn back_gesture_cancels_a_held_press() {
    let (mut host, probe, _) = attached();
    let (_, d) = draw(&mut host, &probe, 0);
    let (x, y) = center(filled(&d, default_theme(false).colors.primary)[0]);
    // The press waits for its timer inside the scroll view: the Down wants no frame.
    assert!(!touch(&mut host, ACTION_DOWN, 0, x, y));
    assert!(host.next_deadline_ns().is_some(), "the press's timer");
    host.back(BACK_STARTED, 0.0, EDGE_LEFT);
    assert_eq!(
        host.core.sent.last().map(|e| e.phase),
        Some(PointerPhase::Cancel),
        "the system took the touch"
    );
    // The press never showed, so nothing is left to draw.
    assert!(!host.frame(FRAME_NS), "no press is left open");
    assert!(probe.drawn.try_recv().is_err(), "nothing drawn");
    assert_eq!(
        host.next_deadline_ns(),
        None,
        "the cancel removed the press's timer"
    );
    // A progress does not touch the pointer.
    let sent = host.core.sent.len();
    host.back(BACK_PROGRESS, 0.5, EDGE_LEFT);
    assert_eq!(host.core.sent.len(), sent);
}
