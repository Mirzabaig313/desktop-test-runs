//! Touches on the core: pointer ids, event times, tool types, cancels, historical samples and
//! the touches another app's window covers.

use super::*;
use crate::host::touch_input::{FLAG_WINDOW_IS_OBSCURED, FLAG_WINDOW_IS_PARTIALLY_OBSCURED};

#[test]
fn touch_routes_pointer_ids() {
    let (mut host, probe, _) = attached();
    let (_, d) = draw(&mut host, &probe, 0);
    let (x, y) = dark_segment(&d);

    // Inside the home screen's scroll view the press waits for its timer, which asks for
    // no frame: the host wakes at its deadline.
    assert!(!touch(&mut host, ACTION_DOWN, 3, x, y), "presses Dark");
    assert!(host.next_deadline_ns().is_some(), "the press's timer");
    // A second finger that lands, travels far and lifts: if it were taken for the first
    // one, its move would end the press without a tap.
    touch(&mut host, ACTION_POINTER_DOWN, 7, 10.0, 10.0);
    touch(&mut host, ACTION_MOVE, 7, 900.0, 2000.0);
    touch(&mut host, ACTION_POINTER_UP, 7, 900.0, 2000.0);
    // A segment shows no press, so the proof that the first finger's gesture got its move and
    // its lift is the tap below: it turns the page dark only if the finger's own events reached
    // it.
    touch(&mut host, ACTION_MOVE, 3, x + 1.0, y);
    assert!(touch(&mut host, ACTION_UP, 3, x + 1.0, y), "taps Dark");
    let (_, d) = draw(&mut host, &probe, 8);
    assert_eq!(d.clear, default_theme(true).colors.background);

    for (action, id, x, y) in [
        (ACTION_DOWN, -1, x, y),
        (ACTION_DOWN, 32, x, y),
        (ACTION_DOWN, i32::MAX, x, y),
        (ACTION_DOWN, 0, f32::NAN, y),
        (ACTION_MOVE, 0, x, f32::INFINITY),
        (99, 0, x, y),
        (-1, 0, x, y),
    ] {
        assert!(!touch(&mut host, action, id, x, y), "{action} {id} {x} {y}");
    }
}

#[test]
fn a_new_gesture_is_never_blocked_by_a_lost_one() {
    let (mut host, probe, _) = attached();
    let (_, d) = draw(&mut host, &probe, 0);
    let (px, py) = center(filled(&d, default_theme(false).colors.primary_fill)[0]);
    let (x, y) = dark_segment(&d);
    // A gesture whose first finger had id 3 lost its Up and its Cancel.
    // Each press waits for its timer inside the scroll view, which asks for no frame.
    assert!(!touch(&mut host, ACTION_DOWN, 3, px, py), "presses Add one");
    assert!(host.next_deadline_ns().is_some(), "the press's timer");
    // The next gesture starts with id 0: it is a new first pointer, not a second one.
    assert!(!touch(&mut host, ACTION_DOWN, 0, x, y), "presses Dark");
    assert!(host.next_deadline_ns().is_some(), "the new press's timer");
    assert!(touch(&mut host, ACTION_UP, 0, x, y), "taps Dark");
    let (mut wanted, d) = draw(&mut host, &probe, 1);
    // The thumb slides to Dark, which asks for frames until it rests; a press left open would
    // keep asking.
    let mut n = 1;
    while wanted && n < 60 {
        n += 1;
        wanted = draw(&mut host, &probe, n).0;
    }
    assert!(!wanted, "no press is left open");
    assert_eq!(d.clear, default_theme(true).colors.background);
    assert_eq!(
        filled(&d, default_theme(true).colors.primary_fill).len(),
        1,
        "Add one shows its resting color again"
    );
}

#[test]
fn touch_times_follow_the_clock_rule() {
    const S: i64 = 1_000_000_000;
    const DAY: i64 = 86_400 * S;
    let (mut host, _, _) = attached();
    let at = |host: &mut TestHost, time_ns: i64| {
        host.touch(PointerSample::new(
            ACTION_MOVE,
            0,
            TOOL_TYPE_FINGER,
            1.0,
            1.0,
            time_ns,
        ));
        host.core.last_touch_ns
    };
    assert_eq!(at(&mut host, 0), 0);
    assert_eq!(at(&mut host, -5), 0, "a negative time keeps the last");
    assert_eq!(at(&mut host, 2_000), 2_000);
    assert_eq!(
        at(&mut host, 1_000),
        2_000,
        "a small step back keeps the last time"
    );
    assert_eq!(at(&mut host, 0), 2_000);
    assert_eq!(at(&mut host, i64::MIN), 2_000);
    assert_eq!(at(&mut host, 100 * S), 100 * S);
    assert_eq!(at(&mut host, 95 * S), 100 * S, "5 s back keeps the last");
    assert_eq!(at(&mut host, 80 * S), 80 * S, "20 s back is a new base");
    // One poisoned event far ahead does not pin the touches after it.
    assert_eq!(at(&mut host, i64::MAX), i64::MAX, "far ahead is a new base");
    assert_eq!(
        at(&mut host, 81 * S),
        81 * S,
        "and the next real time another"
    );
    assert_eq!(at(&mut host, 82 * S), 82 * S);
    assert_eq!(at(&mut host, 82 * S + 2 * DAY), 82 * S + 2 * DAY);
    assert_eq!(at(&mut host, 83 * S), 83 * S);
    // Within a day ahead is ordinary time (an idle app sees no events for long).
    assert_eq!(at(&mut host, 83 * S + DAY), 83 * S + DAY);
    assert_eq!(at(&mut host, 83 * S + DAY - S), 83 * S + DAY);
}

#[test]
fn tool_types_map_to_pointer_kinds() {
    assert_eq!(pointer_kind(TOOL_TYPE_FINGER), PointerKind::Touch);
    assert_eq!(pointer_kind(TOOL_TYPE_STYLUS), PointerKind::Pen);
    assert_eq!(pointer_kind(TOOL_TYPE_ERASER), PointerKind::Pen);
    assert_eq!(pointer_kind(TOOL_TYPE_MOUSE), PointerKind::Mouse);
    for other in [0, 5, -1, i32::MAX, i32::MIN] {
        assert_eq!(pointer_kind(other), PointerKind::Touch, "{other}");
    }
}

#[test]
fn cancel_ends_a_press() {
    let (mut host, probe, _) = attached();
    let (_, d) = draw(&mut host, &probe, 0);
    let (x, y) = center(filled(&d, default_theme(false).colors.primary_fill)[0]);
    // A resting finger wants no frames of its own: inside the home screen's scroll view
    // the highlight waits for a 100 ms timer, and the frame at its deadline shows it.
    assert!(!touch(&mut host, ACTION_DOWN, 0, x, y));
    assert!(host.next_deadline_ns().is_some(), "the press's timer");
    let (_, d) = draw(&mut host, &probe, 8);
    assert_eq!(
        filled(&d, default_theme(false).colors.primary_pressed).len(),
        1,
        "Add one shows pressed"
    );
    assert!(touch(&mut host, ACTION_CANCEL, 0, 0.0, 0.0));
    let (wanted, d) = draw(&mut host, &probe, 9);
    assert!(!wanted);
    assert_eq!(
        filled(&d, default_theme(false).colors.primary).len(),
        1,
        "Add one shows its resting color again"
    );
    assert!(!host.frame(10 * FRAME_NS));
}

/// The Tonal "Reset" button beside the filled "Add one" (`add_one`): the quad on the same row
/// with the same height, to its right. It rests on the surface colour, which cards share, so it
/// is found by place.
fn reset_beside(d: &Drawn, add_one: [f32; 4]) -> [f32; 4] {
    d.quads
        .iter()
        .map(|(b, _)| *b)
        .find(|b| b[1] == add_one[1] && b[3] == add_one[3] && b[0] > add_one[0])
        .expect("Reset sits beside Add one")
}

/// `ACTION_CANCEL` takes every touch, whichever pointer it names (`HostActivity` sends 0).
/// Here the gesture's finger has id 1 (ids are reused, so a first finger may carry any) and
/// a second finger, id 0, is down beside it on Reset: the cancel ends both, the press under id 1
/// included.
#[test]
fn cancel_ends_every_fingers_gesture() {
    let (mut host, probe, _) = attached();
    let (_, d) = draw(&mut host, &probe, 0);
    let add_one = filled(&d, default_theme(false).colors.primary)[0];
    let (x, y) = center(add_one);
    touch(&mut host, ACTION_DOWN, 1, x, y);
    let (x0, y0) = center(reset_beside(&d, add_one));
    touch(&mut host, ACTION_POINTER_DOWN, 0, x0, y0);
    let (_, d) = draw(&mut host, &probe, 8);
    assert_eq!(
        filled(&d, default_theme(false).colors.primary_pressed),
        [add_one],
        "Add one shows pressed under finger 1"
    );
    touch(&mut host, ACTION_CANCEL, 0, 0.0, 0.0);
    let (wanted, d) = draw(&mut host, &probe, 9);
    assert!(!wanted);
    assert_eq!(
        filled(&d, default_theme(false).colors.primary).len(),
        1,
        "Add one shows its resting color again"
    );
    // Lifting finger 1 afterwards taps nothing: its gesture is over.
    touch(&mut host, ACTION_UP, 1, x, y);
    assert!(!host.frame(10 * FRAME_NS));
}

#[test]
fn historical_samples_routed_in_order() {
    let (mut host, _, _) = attached();
    host.touch(PointerSample::new(
        ACTION_DOWN,
        0,
        TOOL_TYPE_FINGER,
        100.0,
        100.0,
        1_000,
    ));
    // One ACTION_MOVE as `HostActivity` sends it: each historical sample with its own
    // time, oldest first, then the current sample.
    for (x, t) in [(110.0, 2_000), (120.0, 3_000), (130.0, 4_000)] {
        host.touch(PointerSample::new(
            ACTION_MOVE,
            0,
            TOOL_TYPE_FINGER,
            x,
            100.0,
            t,
        ));
    }
    // A sample whose time went back keeps the latest time; its position still counts.
    host.touch(PointerSample::new(
        ACTION_MOVE,
        0,
        TOOL_TYPE_FINGER,
        140.0,
        100.0,
        3_500,
    ));
    host.touch(PointerSample::new(
        ACTION_UP,
        0,
        TOOL_TYPE_FINGER,
        140.0,
        100.0,
        5_000,
    ));
    let sent: Vec<_> = host
        .core
        .sent
        .iter()
        .map(|e| (e.phase, e.x, e.time_ns))
        .collect();
    assert_eq!(
        sent,
        [
            (PointerPhase::Cancel, 0.0, 1_000),
            (PointerPhase::Down, 100.0, 1_000),
            (PointerPhase::Move, 110.0, 2_000),
            (PointerPhase::Move, 120.0, 3_000),
            (PointerPhase::Move, 130.0, 4_000),
            (PointerPhase::Move, 140.0, 4_000),
            (PointerPhase::Up, 140.0, 5_000),
        ]
    );
}

// ---- obscured touches (spec 10.2) ----

/// A finger event at time 1 ns with the `MotionEvent` flags `flags`.
fn flagged(host: &mut TestHost, action: i32, id: i32, flags: i32, at: (f32, f32)) -> bool {
    let sample = PointerSample::new(action, id, TOOL_TYPE_FINGER, at.0, at.1, 1);
    host.touch(sample.with_flags(flags))
}

/// An attached host on the gallery's home screen and the middle of the theme control's Dark
/// segment: a tap there turns the page dark.
fn on_dark_button(config: AppConfig) -> (TestHost, Probe, (f32, f32)) {
    let (mut host, probe, _) = attached_with(config);
    let (_, d) = draw(&mut host, &probe, 0);
    let at = dark_segment(&d);
    (host, probe, at)
}

fn phases(host: &TestHost) -> Vec<PointerPhase> {
    host.core.sent.iter().map(|e| e.phase).collect()
}

/// Whether the page is dark after a frame.
fn page_is_dark(host: &mut TestHost, probe: &Probe, frame: i64) -> bool {
    draw(host, probe, frame).1.clear == default_theme(true).colors.background
}

#[test]
fn an_obscured_down_starts_no_gesture() {
    let (mut host, probe, at) = on_dark_button(gallery());
    let obscured = FLAG_WINDOW_IS_OBSCURED;
    assert!(!flagged(&mut host, ACTION_DOWN, 3, obscured, at));
    assert_eq!(
        phases(&host),
        [PointerPhase::Cancel],
        "the app saw no touch, only the end of any gesture left open"
    );
    assert!(host.next_deadline_ns().is_none(), "no press timer started");
    // The finger lifts after the overlay went: its gesture never started, so nothing taps.
    assert!(!flagged(&mut host, ACTION_UP, 3, 0, at));
    assert_eq!(
        phases(&host),
        [PointerPhase::Cancel],
        "the Up of a dropped pointer is dropped"
    );
    // The next, clean gesture is a whole one.
    assert!(!flagged(&mut host, ACTION_DOWN, 3, 0, at));
    flagged(&mut host, ACTION_UP, 3, 0, at);
    assert_eq!(
        phases(&host),
        [
            PointerPhase::Cancel,
            PointerPhase::Cancel,
            PointerPhase::Down,
            PointerPhase::Up
        ]
    );
    assert!(page_is_dark(&mut host, &probe, 1));
}

#[test]
fn a_clean_down_then_an_obscured_move_cancels() {
    let (mut host, _, at) = on_dark_button(gallery());
    let obscured = FLAG_WINDOW_IS_OBSCURED;
    flagged(&mut host, ACTION_DOWN, 0, 0, at);
    assert_eq!(phases(&host), [PointerPhase::Cancel, PointerPhase::Down]);
    flagged(&mut host, ACTION_MOVE, 0, obscured, at);
    assert_eq!(phases(&host).last(), Some(&PointerPhase::Cancel));
    let after_cancel = host.core.sent.len();
    // Its later events are dropped, covered or not, and its Up taps nothing.
    flagged(&mut host, ACTION_MOVE, 0, 0, at);
    flagged(&mut host, ACTION_UP, 0, 0, at);
    assert_eq!(
        host.core.sent.len(),
        after_cancel,
        "nothing after the Cancel"
    );
    assert!(!phases(&host).contains(&PointerPhase::Up), "no tap");
}

#[test]
fn a_clean_down_then_an_obscured_up_cancels() {
    let (mut host, _, at) = on_dark_button(gallery());
    flagged(&mut host, ACTION_DOWN, 0, 0, at);
    flagged(&mut host, ACTION_UP, 0, FLAG_WINDOW_IS_OBSCURED, at);
    assert_eq!(
        phases(&host),
        [
            PointerPhase::Cancel,
            PointerPhase::Down,
            PointerPhase::Cancel
        ]
    );
    assert!(!phases(&host).contains(&PointerPhase::Up), "never a tap");
}

#[test]
fn a_partly_obscured_touch_passes() {
    let (mut host, probe, at) = on_dark_button(gallery());
    let partly = FLAG_WINDOW_IS_PARTIALLY_OBSCURED;
    flagged(&mut host, ACTION_DOWN, 0, partly, at);
    flagged(&mut host, ACTION_MOVE, 0, partly, at);
    flagged(&mut host, ACTION_UP, 0, partly, at);
    assert_eq!(
        phases(&host),
        [
            PointerPhase::Cancel,
            PointerPhase::Down,
            PointerPhase::Move,
            PointerPhase::Up
        ]
    );
    assert!(page_is_dark(&mut host, &probe, 1));
}

#[test]
fn unknown_flag_bits_are_ignored() {
    // Every bit but the two known ones, set: the touch is neither obscured nor partly.
    let others = !(FLAG_WINDOW_IS_OBSCURED | FLAG_WINDOW_IS_PARTIALLY_OBSCURED);
    let (mut host, probe, at) = on_dark_button(gallery());
    flagged(&mut host, ACTION_DOWN, 0, others, at);
    flagged(&mut host, ACTION_UP, 0, others, at);
    assert!(
        page_is_dark(&mut host, &probe, 1),
        "other bits do not drop a touch"
    );
    // And they do not hide the obscured bit.
    let (mut host, _, at) = on_dark_button(gallery());
    assert!(!flagged(
        &mut host,
        ACTION_DOWN,
        0,
        others | FLAG_WINDOW_IS_OBSCURED,
        at
    ));
    assert_eq!(phases(&host), [PointerPhase::Cancel], "dropped");
}

#[test]
fn accept_obscured_touches_keeps_todays_behaviour() {
    let (mut host, probe, at) = on_dark_button(gallery().accept_obscured_touches());
    let obscured = FLAG_WINDOW_IS_OBSCURED;
    flagged(&mut host, ACTION_DOWN, 0, obscured, at);
    flagged(&mut host, ACTION_MOVE, 0, obscured, at);
    flagged(&mut host, ACTION_UP, 0, obscured, at);
    assert_eq!(
        phases(&host),
        [
            PointerPhase::Cancel,
            PointerPhase::Down,
            PointerPhase::Move,
            PointerPhase::Up
        ]
    );
    assert!(
        page_is_dark(&mut host, &probe, 1),
        "the obscured tap landed"
    );
}

#[test]
fn an_obscured_up_after_a_drop_starts_nothing() {
    let (mut host, _, at) = on_dark_button(gallery());
    let obscured = FLAG_WINDOW_IS_OBSCURED;
    flagged(&mut host, ACTION_DOWN, 0, obscured, at);
    flagged(&mut host, ACTION_MOVE, 0, obscured, at);
    assert!(!flagged(&mut host, ACTION_UP, 0, obscured, at));
    assert_eq!(
        phases(&host),
        [PointerPhase::Cancel],
        "no Cancel of its own: nothing had started"
    );
    assert!(host.next_deadline_ns().is_none());
}

#[test]
fn an_up_ends_the_drop_of_its_pointer() {
    let (mut host, _, at) = on_dark_button(gallery());
    flagged(&mut host, ACTION_DOWN, 0, FLAG_WINDOW_IS_OBSCURED, at);
    flagged(&mut host, ACTION_UP, 0, 0, at);
    assert_eq!(phases(&host), [PointerPhase::Cancel]);
    // A move of that pointer id with no Down before it (a lost Down) is a clean event again.
    flagged(&mut host, ACTION_MOVE, 0, 0, at);
    assert_eq!(phases(&host), [PointerPhase::Cancel, PointerPhase::Move]);
}

#[test]
fn bad_flag_values_are_judged_by_their_bits() {
    // Every i32 is a possible `flags`: negative, all ones, the extremes. Only bit 0 (the
    // obscured flag) drops a touch; nothing fails.
    for (flags, dropped) in [
        (i32::MIN, false),
        (i32::MAX, true),
        (-1, true),
        (-2, false),
        (0x7fff_fffe, false),
        (i32::MIN | 1, true),
    ] {
        let (mut host, _, at) = on_dark_button(gallery());
        flagged(&mut host, ACTION_DOWN, 0, flags, at);
        flagged(&mut host, ACTION_UP, 0, flags, at);
        assert_eq!(
            phases(&host).contains(&PointerPhase::Down),
            !dropped,
            "{flags:#x}"
        );
    }
    // A bad pointer id is refused whatever the flags.
    let (mut host, _, at) = on_dark_button(gallery());
    for flags in [0, -1, FLAG_WINDOW_IS_OBSCURED] {
        for id in [-1, 32, i32::MAX] {
            assert!(!flagged(&mut host, ACTION_DOWN, id, flags, at), "{id}");
        }
    }
    assert!(host.core.sent.is_empty());
}

// ---- several fingers, and the ways the drop state resets ----

/// The phase and pointer id of every event the app got, in order.
fn delivered(host: &TestHost) -> Vec<(PointerPhase, u32)> {
    host.core.sent.iter().map(|e| (e.phase, e.id)).collect()
}

const OBSCURED: i32 = FLAG_WINDOW_IS_OBSCURED;

#[test]
fn an_obscured_pointer_down_drops_only_its_pointer() {
    let (mut host, _, at) = on_dark_button(gallery());
    flagged(&mut host, ACTION_DOWN, 0, 0, at);
    flagged(&mut host, ACTION_POINTER_DOWN, 1, OBSCURED, at);
    flagged(&mut host, ACTION_MOVE, 0, 0, at);
    flagged(&mut host, ACTION_MOVE, 1, 0, at);
    // The dropped pointer's Up is dropped, covered or not, and cancels nothing of finger 0.
    flagged(&mut host, ACTION_POINTER_UP, 1, OBSCURED, at);
    flagged(&mut host, ACTION_MOVE, 0, 0, at);
    flagged(&mut host, ACTION_UP, 0, 0, at);
    assert_eq!(
        delivered(&host),
        [
            (PointerPhase::Cancel, 0),
            (PointerPhase::Down, 0),
            (PointerPhase::Move, 0),
            (PointerPhase::Move, 0),
            (PointerPhase::Up, 0),
        ]
    );
}

#[test]
fn a_clean_pointer_down_keeps_an_obscured_pointer_dropped() {
    let (mut host, _, at) = on_dark_button(gallery());
    flagged(&mut host, ACTION_DOWN, 0, OBSCURED, at);
    flagged(&mut host, ACTION_POINTER_DOWN, 1, 0, at);
    flagged(&mut host, ACTION_MOVE, 0, 0, at);
    flagged(&mut host, ACTION_MOVE, 1, 0, at);
    flagged(&mut host, ACTION_POINTER_UP, 0, 0, at);
    flagged(&mut host, ACTION_UP, 1, 0, at);
    assert_eq!(
        delivered(&host),
        [
            (PointerPhase::Cancel, 0),
            (PointerPhase::Down, 1),
            (PointerPhase::Move, 1),
            (PointerPhase::Up, 1),
        ]
    );
}

#[test]
fn cancel_reaches_the_app_whatever_the_flags() {
    let (mut host, _, at) = on_dark_button(gallery());
    flagged(&mut host, ACTION_DOWN, 0, 0, at);
    flagged(&mut host, ACTION_CANCEL, 0, OBSCURED, at);
    assert_eq!(
        delivered(&host),
        [
            (PointerPhase::Cancel, 0),
            (PointerPhase::Down, 0),
            (PointerPhase::Cancel, 0),
        ]
    );
}

/// `cancelTouch` sends a Cancel with flags 0 on pause, focus loss and surface loss.
#[test]
fn cancel_forgets_every_dropped_pointer() {
    let (mut host, _, at) = on_dark_button(gallery());
    flagged(&mut host, ACTION_DOWN, 0, OBSCURED, at);
    flagged(&mut host, ACTION_CANCEL, 0, 0, at);
    flagged(&mut host, ACTION_MOVE, 0, 0, at);
    assert_eq!(
        delivered(&host),
        [
            (PointerPhase::Cancel, 0),
            (PointerPhase::Cancel, 0),
            (PointerPhase::Move, 0),
        ]
    );
}

#[test]
fn a_down_forgets_every_dropped_pointer() {
    let (mut host, _, at) = on_dark_button(gallery());
    flagged(&mut host, ACTION_DOWN, 0, 0, at);
    flagged(&mut host, ACTION_POINTER_DOWN, 1, OBSCURED, at);
    // The Up and the Cancel of that gesture are lost; a new gesture begins.
    flagged(&mut host, ACTION_DOWN, 0, 0, at);
    flagged(&mut host, ACTION_MOVE, 1, 0, at);
    assert_eq!(
        delivered(&host),
        [
            (PointerPhase::Cancel, 0),
            (PointerPhase::Down, 0),
            (PointerPhase::Cancel, 0),
            (PointerPhase::Down, 0),
            (PointerPhase::Move, 1),
        ]
    );
}

#[test]
fn a_reused_pointer_id_is_judged_afresh() {
    for lost_up in [false, true] {
        let (mut host, _, at) = on_dark_button(gallery());
        flagged(&mut host, ACTION_DOWN, 0, OBSCURED, at);
        if !lost_up {
            flagged(&mut host, ACTION_UP, 0, 0, at);
        }
        flagged(&mut host, ACTION_POINTER_DOWN, 0, 0, at);
        flagged(&mut host, ACTION_MOVE, 0, 0, at);
        let tail = &delivered(&host)[delivered(&host).len() - 2..];
        assert_eq!(
            tail,
            [(PointerPhase::Down, 0), (PointerPhase::Move, 0)],
            "lost_up {lost_up}"
        );
    }
}

#[test]
fn an_obscured_down_ends_a_stale_gesture() {
    let (mut host, probe, _) = attached();
    let (_, d) = draw(&mut host, &probe, 0);
    let (x, y) = center(filled(&d, default_theme(false).colors.primary_fill)[0]);
    touch(&mut host, ACTION_DOWN, 0, x, y);
    let (_, d) = draw(&mut host, &probe, 8);
    assert_eq!(
        filled(&d, default_theme(false).colors.primary_pressed).len(),
        1
    );
    // The Up of that gesture is lost, and an overlay covers the next Down: the stale press
    // ends, and the dropped Down itself starts nothing.
    assert!(flagged(&mut host, ACTION_DOWN, 3, OBSCURED, (x, y)));
    let (_, d) = draw(&mut host, &probe, 9);
    assert_eq!(filled(&d, default_theme(false).colors.primary).len(), 1);
    assert_eq!(
        delivered(&host),
        [
            (PointerPhase::Cancel, 0),
            (PointerPhase::Down, 0),
            (PointerPhase::Cancel, 0),
        ]
    );
}

// ---- one pointer's cancel ----

/// Finger 1 presses Dark and finger 5 lands beside it: the host after both.
fn two_fingers_down() -> (TestHost, Probe, (f32, f32)) {
    let (mut host, probe, at) = on_dark_button(gallery());
    flagged(&mut host, ACTION_DOWN, 1, 0, at);
    flagged(&mut host, ACTION_POINTER_DOWN, 5, 0, (10.0, 10.0));
    (host, probe, at)
}

#[test]
fn a_pointer_cancel_leaves_another_fingers_press() {
    let (mut host, probe, at) = two_fingers_down();
    host.core.cancel_pointer(5, 2);
    assert_eq!(delivered(&host).last(), Some(&(PointerPhase::Cancel, 5)));
    assert!(flagged(&mut host, ACTION_UP, 1, 0, at), "finger 1 taps");
    assert!(page_is_dark(&mut host, &probe, 8));
}

#[test]
fn a_pointer_cancel_ends_its_own_press() {
    let (mut host, _, at) = two_fingers_down();
    host.core.cancel_pointer(1, 2);
    assert!(host.next_deadline_ns().is_none(), "the press's timer went");
    assert!(
        !flagged(&mut host, ACTION_UP, 1, 0, at),
        "its Up taps nothing"
    );
    // The next finger is the first one again, with no Down that cancels everything.
    flagged(&mut host, ACTION_POINTER_DOWN, 2, 0, at);
    assert!(flagged(&mut host, ACTION_POINTER_UP, 2, 0, at), "taps");
}

#[test]
fn a_pointer_cancel_is_checked_like_a_touch() {
    let (mut host, _, _) = two_fingers_down();
    let sent = host.core.sent.len();
    for id in [-1, 32, i32::MIN, i32::MAX] {
        assert!(!host.core.cancel_pointer(id, 900));
    }
    assert_eq!(host.core.sent.len(), sent, "no such pointer");
    assert_eq!(host.core.last_touch_ns, 1, "and no time taken");
    host.core.cancel_pointer(5, 900);
    // A step back and no time keep the last one.
    for time_ns in [400, 0, -1] {
        host.core.cancel_pointer(5, time_ns);
        assert_eq!(host.core.sent.last().map(|e| e.time_ns), Some(900));
    }
}

#[test]
fn a_pointer_cancel_ends_only_its_drop() {
    let (mut host, _, at) = on_dark_button(gallery());
    for id in [0, 1] {
        flagged(&mut host, ACTION_POINTER_DOWN, id, OBSCURED, at);
    }
    assert!(!host.core.cancel_pointer(1, 2));
    assert!(delivered(&host).is_empty(), "the app never saw pointer 1");
    flagged(&mut host, ACTION_MOVE, 0, 0, at);
    assert!(delivered(&host).is_empty(), "pointer 0 stays dropped");
    flagged(&mut host, ACTION_MOVE, 1, 0, at);
    assert_eq!(delivered(&host), [(PointerPhase::Move, 1)]);
}
