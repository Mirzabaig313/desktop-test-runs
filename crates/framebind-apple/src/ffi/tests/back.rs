//! `framebind_host_back`, `framebind_host_can_go_back` and `framebind_host_back_swipe`: system
//! Back and the left-edge pan, through the exports, on the gallery and on a root that records.

use super::*;
use crate::codes::{
    BACK_CANCELLED, BACK_INVOKED, BACK_PROGRESS, BACK_STARTED, EDGE_LEFT, EDGE_NONE, EDGE_RIGHT,
    SWIPE_BEGIN, SWIPE_CANCEL, SWIPE_END, SWIPE_MOVE,
};
use framebind_core::BackEdge;

/// The events the recording app got since the last call.
pub(super) fn recorded() -> Vec<BackEvent> {
    BACK_EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

/// The recording app drawing into a fake backend at 780 by 1688 px, so a swipe's width is 780.
fn recorder_host() -> (i64, Clock) {
    APP_MODE.set(AppMode::BackRecorder);
    let (fake, _probe) = FakeBackend::new();
    let (host, clock) = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    recorded();
    (host, clock)
}

/// The recording app with no layer attached.
fn recorder_host_without_layer() -> i64 {
    APP_MODE.set(AppMode::BackRecorder);
    let host = new_host();
    APP_MODE.set(AppMode::Declared);
    host
}

fn swipe(host: i64, phase: i32, dx_px: f32, vx: f32) -> bool {
    framebind_host_back_swipe(host, phase, dx_px, vx)
}

pub(super) fn started_left() -> BackEvent {
    BackEvent::Started {
        edge: BackEdge::Left,
    }
}

#[test]
fn back_pops_the_list_page() {
    let (host, mut clock) = list_host();
    assert!(framebind_host_can_go_back(host), "List has a page below");
    assert!(framebind_host_back(host, BACK_INVOKED, 0.0, EDGE_NONE));
    settle(host, &mut clock);
    assert!(!framebind_host_can_go_back(host), "Home is the root");
    assert!(!shows(host, "Back"), "the List page is gone");
    assert!(shows(host, "List"), "Home shows its List card");
    framebind_host_destroy(host);
}

#[test]
fn back_on_home_is_not_handled() {
    let (host, _clock) = home_host();
    assert!(!framebind_host_can_go_back(host));
    assert!(!framebind_host_back(host, BACK_INVOKED, 0.0, EDGE_NONE));
    framebind_host_destroy(host);
}

#[test]
fn back_refuses_unknown_kinds_and_nan() {
    let (host, mut clock) = recorder_host();
    for (kind, fraction) in [
        (9, 0.0),
        (-1, 0.0),
        (BACK_PROGRESS, f32::NAN),
        (BACK_PROGRESS, f32::INFINITY),
    ] {
        assert!(!framebind_host_back(host, kind, fraction, EDGE_NONE));
    }
    assert_eq!(recorded(), vec![], "the app heard nothing");
    // No settle first: a frame a refused call asked for would be cleared by it.
    assert!(!frame_due(host), "and no frame is wanted");
    settle(host, &mut clock);
    framebind_host_destroy(host);
}

#[test]
fn an_unknown_edge_is_neutral() {
    // `framebind_host`'s `back_event` takes an edge it does not know as no edge, as Android's
    // `nativeBack` does (a newer system's edge must not lose the gesture): the host keeps it.
    let (host, _clock) = recorder_host();
    assert!(framebind_host_back(host, BACK_STARTED, 0.0, 9));
    assert!(framebind_host_back(host, BACK_STARTED, 0.0, -3));
    assert!(framebind_host_back(host, BACK_STARTED, 0.0, EDGE_LEFT));
    assert!(framebind_host_back(host, BACK_STARTED, 0.0, EDGE_RIGHT));
    assert_eq!(
        recorded(),
        vec![
            BackEvent::Started {
                edge: BackEdge::None
            },
            BackEvent::Started {
                edge: BackEdge::None
            },
            started_left(),
            BackEvent::Started {
                edge: BackEdge::Right
            },
        ]
    );
    framebind_host_destroy(host);
}

#[test]
fn a_swipe_without_a_layer_is_refused() {
    // Never attached: the width is 0, and a swipe's fraction would be 0 / 0.
    let host = recorder_host_without_layer();
    assert!(!swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(!swipe(host, SWIPE_MOVE, 10.0, 0.0));
    assert!(!swipe(host, SWIPE_END, 0.0, 9_000.0));
    assert!(!swipe(host, SWIPE_CANCEL, 0.0, 0.0), "nothing to cancel");
    assert_eq!(recorded(), vec![], "the app heard nothing");
    framebind_host_destroy(host);

    // Detached: the layer went, and so did the width.
    let (host, _clock) = recorder_host();
    framebind_host_detach_layer(host);
    assert!(!swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(!swipe(host, SWIPE_MOVE, 10.0, 0.0));
    assert_eq!(recorded(), vec![], "the app heard nothing");
    framebind_host_destroy(host);
}

#[test]
fn detach_cancels_a_running_swipe() {
    let (host, _clock) = recorder_host();
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(swipe(host, SWIPE_MOVE, 100.0, 0.0));
    framebind_host_detach_layer(host);
    assert_eq!(
        recorded(),
        vec![
            started_left(),
            BackEvent::Progress {
                fraction: 100.0 / 780.0
            },
            BackEvent::Cancelled
        ],
        "the detach ends the swipe the app was told of"
    );
    assert!(!swipe(host, SWIPE_MOVE, 100.0, 0.0), "and it is over");
    assert!(!swipe(host, SWIPE_END, 0.0, 9_000.0));
    assert_eq!(recorded(), vec![]);
    framebind_host_destroy(host);
}

#[test]
fn a_resize_sets_the_width_of_the_swipe() {
    let (host, _clock) = recorder_host();
    assert!(framebind_host_resize(host, 400, 800));
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(swipe(host, SWIPE_MOVE, 100.0, 0.0));
    assert_eq!(
        recorded(),
        vec![started_left(), BackEvent::Progress { fraction: 0.25 }],
        "a quarter of the new width"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_real_attach_sets_the_swipe_width() {
    // The other swipe tests attach through the test-only `attach_backend`; this one takes the
    // path the shell takes, a real layer, where `attach_layer` sets the width.
    let host = recorder_host_without_layer();
    let Some(_layer) = attached(host, 400) else {
        framebind_host_destroy(host);
        return;
    };
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(swipe(host, SWIPE_MOVE, 100.0, 0.0));
    assert_eq!(
        recorded(),
        vec![started_left(), BackEvent::Progress { fraction: 0.25 }],
        "a quarter of the attached 400 px"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_failed_attach_ends_the_swipe() {
    let (host, _clock) = recorder_host();
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    let object = NSObject::new();
    // SAFETY: `object` is a live Objective-C object; the backend checks its class before it
    // sends it a message.
    assert!(!unsafe { framebind_host_attach_layer(host, as_ptr(&object), 64, 64) });
    assert_eq!(
        recorded(),
        vec![started_left(), BackEvent::Cancelled],
        "the layer went, so the swipe the app was told of is over"
    );
    assert!(
        !swipe(host, SWIPE_BEGIN, 0.0, 0.0),
        "and there is no width to begin on"
    );
    assert_eq!(recorded(), vec![]);
    framebind_host_destroy(host);
}

#[test]
fn a_swipe_on_home_starts_nothing() {
    let (host, _clock) = home_host();
    assert!(!swipe(host, SWIPE_BEGIN, 0.0, 0.0), "Home cannot go back");
    assert!(!swipe(host, SWIPE_MOVE, 300.0, 0.0));
    assert!(!swipe(host, SWIPE_END, 0.0, 9_000.0));
    framebind_host_destroy(host);
}

/// UI-thread heap operations of `framebind_host_can_go_back`, which the shell calls after every
/// frame.
const CAN_GO_BACK_HEAP_OPS: u64 = 0;

#[test]
fn can_go_back_allocates_nothing() {
    let (host, _clock) = list_host();
    assert!(framebind_host_can_go_back(host), "warm");
    let mut answer = false;
    let ops = heap::ops_here(|| answer = framebind_host_can_go_back(host));
    assert!(answer, "List can go back");
    assert_eq!(ops, CAN_GO_BACK_HEAP_OPS);
    let (home, _clock) = home_host();
    assert!(!framebind_host_can_go_back(home), "warm");
    let ops = heap::ops_here(|| answer = framebind_host_can_go_back(home));
    assert!(!answer, "Home cannot");
    assert_eq!(ops, CAN_GO_BACK_HEAP_OPS);
    framebind_host_destroy(home);
    framebind_host_destroy(host);
}

#[test]
fn an_edge_swipe_move_counts_its_heap() {
    let (host, mut clock) = list_host();
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    // Warm up: the first events build the navigator's gesture and size its buffers.
    for _ in 0..4 {
        assert!(swipe(host, SWIPE_MOVE, 10.0, 0.0));
        framebind_host_frame(host, clock.next());
    }
    let through_export = heap::ops_here(|| {
        assert!(swipe(host, SWIPE_MOVE, 10.0, 0.0));
    });
    framebind_host_frame(host, clock.next());
    let fraction = 60.0 / 780.0;
    let mut held = host_of(host).expect("a live host");
    let through_core = heap::ops_here(|| {
        assert!(
            held.core_mut()
                .back(BACK_PROGRESS, fraction, EDGE_NONE, &mut NoAccent)
        );
    });
    drop(held);
    // Both counts are the app's own signal writes, so the test pins no number: the core
    // allocates (so the equality cannot hold at 0 against 0) and the export adds nothing.
    assert!(
        through_core > 0,
        "a Progress allocates, so counts can differ"
    );
    assert_eq!(through_export, through_core, "the swipe adds nothing");
    assert!(swipe(host, SWIPE_CANCEL, 0.0, 0.0));
    framebind_host_destroy(host);
}

#[test]
fn back_adds_no_heap_over_the_core() {
    let (host, mut clock) = list_host();
    assert!(framebind_host_back(host, BACK_STARTED, 0.0, EDGE_LEFT));
    for step in 1..=4 {
        let fraction = step as f32 / 20.0;
        assert!(framebind_host_back(
            host,
            BACK_PROGRESS,
            fraction,
            EDGE_NONE
        ));
        framebind_host_frame(host, clock.next());
    }
    let through_export = heap::ops_here(|| {
        assert!(framebind_host_back(host, BACK_PROGRESS, 0.30, EDGE_NONE));
    });
    framebind_host_frame(host, clock.next());
    let mut held = host_of(host).expect("a live host");
    let through_core = heap::ops_here(|| {
        assert!(
            held.core_mut()
                .back(BACK_PROGRESS, 0.35, EDGE_NONE, &mut NoAccent)
        );
    });
    drop(held);
    assert!(
        through_core > 0,
        "a Progress allocates, so counts can differ"
    );
    assert_eq!(through_export, through_core, "the export adds nothing");
    assert!(framebind_host_back(host, BACK_CANCELLED, 0.0, EDGE_NONE));
    framebind_host_destroy(host);
}

#[test]
fn a_back_start_cancels_the_press() {
    // A chip pressed, then the edge pan starts, then the press ends: the system took the gesture,
    // so the chip is not tapped.
    let tapped_after = |start_swipe: bool| {
        let (host, mut clock) = list_host();
        let chip = middle_px(host, "Starred");
        mouse(host, TOUCH_BEGAN, chip, &mut clock, true);
        if start_swipe {
            assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
        }
        mouse(host, TOUCH_ENDED, chip, &mut clock, false);
        settle(host, &mut clock);
        let tapped = chip_is_chosen(host, "Starred");
        framebind_host_destroy(host);
        tapped
    };
    assert!(tapped_after(false), "without the swipe the click taps");
    assert!(!tapped_after(true), "with it the press is cancelled");
}

#[test]
fn an_edge_swipe_past_half_goes_back() {
    let (host, mut clock) = list_host();
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    for _ in 0..4 {
        assert!(swipe(host, SWIPE_MOVE, 100.0, 0.0));
        framebind_host_frame(host, clock.next());
    }
    assert!(swipe(host, SWIPE_END, 0.0, 0.0));
    settle(host, &mut clock);
    assert!(!shows(host, "Back"), "400 of 780 px goes back");
    assert!(shows(host, "List"), "to Home");
    framebind_host_destroy(host);
}

#[test]
fn a_short_slow_edge_swipe_returns() {
    let (host, mut clock) = list_host();
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(swipe(host, SWIPE_MOVE, 100.0, 0.0));
    framebind_host_frame(host, clock.next());
    assert!(swipe(host, SWIPE_END, 0.0, 100.0));
    settle(host, &mut clock);
    assert!(shows(host, "Back"), "the List page stays");
    assert!(framebind_host_can_go_back(host));
    framebind_host_destroy(host);
}

#[test]
fn an_edge_swipe_reports_each_event() {
    let (host, _clock) = recorder_host();
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    for _ in 0..3 {
        assert!(swipe(host, SWIPE_MOVE, 100.0, 0.0));
    }
    // 300 of 780 px is under half; 2,000 px/s is 1,000 dp/s at scale 2, over the release speed.
    assert!(swipe(host, SWIPE_END, 0.0, 2_000.0));
    assert_eq!(
        recorded(),
        vec![
            started_left(),
            BackEvent::Progress {
                fraction: 100.0 / 780.0
            },
            BackEvent::Progress {
                fraction: 200.0 / 780.0
            },
            BackEvent::Progress {
                fraction: 300.0 / 780.0
            },
            BackEvent::Invoked,
        ]
    );
    framebind_host_destroy(host);
}

#[test]
fn the_release_speed_is_judged_in_dp() {
    // 900 px/s at scale 2 is 450 dp/s, under the 500 dp/s that goes back: a slow release.
    let (host, _clock) = recorder_host();
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(swipe(host, SWIPE_MOVE, 100.0, 0.0));
    assert!(swipe(host, SWIPE_END, 0.0, 900.0));
    assert_eq!(
        recorded(),
        vec![
            started_left(),
            BackEvent::Progress {
                fraction: 100.0 / 780.0
            },
            BackEvent::Cancelled
        ]
    );
    framebind_host_destroy(host);
}

#[test]
fn a_cancelled_edge_swipe_cancels() {
    let (host, _clock) = recorder_host();
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(swipe(host, SWIPE_MOVE, 800.0, 0.0));
    assert!(swipe(host, SWIPE_CANCEL, 0.0, 0.0));
    assert!(!swipe(host, SWIPE_END, 0.0, 9_000.0), "the swipe is over");
    assert_eq!(
        recorded(),
        vec![
            started_left(),
            BackEvent::Progress { fraction: 1.0 },
            BackEvent::Cancelled
        ]
    );
    framebind_host_destroy(host);
}

#[test]
fn a_second_begin_restarts_the_swipe() {
    let (host, _clock) = recorder_host();
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(swipe(host, SWIPE_MOVE, 100.0, 0.0));
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(swipe(host, SWIPE_MOVE, 78.0, 0.0));
    assert_eq!(
        recorded(),
        vec![
            started_left(),
            BackEvent::Progress {
                fraction: 100.0 / 780.0
            },
            BackEvent::Cancelled,
            started_left(),
            BackEvent::Progress { fraction: 0.1 },
        ],
        "the lost swipe is cancelled and the new one starts from 0"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_swipe_refuses_bad_values() {
    let (host, _clock) = recorder_host();
    // No swipe runs: a move, an end and an unknown phase change nothing.
    assert!(!swipe(host, SWIPE_MOVE, 10.0, 0.0));
    assert!(!swipe(host, SWIPE_END, 0.0, 0.0));
    assert!(!swipe(host, 9, 0.0, 0.0));
    assert!(!swipe(host, -1, 0.0, 0.0));
    assert_eq!(recorded(), vec![]);
    assert!(!frame_due(host), "a refused phase wants no frame");
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    // A swipe runs: a value that is not finite changes nothing, whatever the phase.
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!swipe(host, SWIPE_MOVE, bad, 0.0), "dx {bad}");
        assert!(!swipe(host, SWIPE_MOVE, 0.0, bad), "vx {bad}");
        assert!(!swipe(host, SWIPE_BEGIN, bad, 0.0), "begin dx {bad}");
        assert!(!swipe(host, SWIPE_END, 0.0, bad), "end vx {bad}");
        assert!(!swipe(host, SWIPE_END, bad, 0.0), "end dx {bad}");
    }
    assert!(!swipe(host, 9, 0.0, 0.0));
    // Every refusal left the swipe as it was: a cancel ends it, with one event.
    assert!(swipe(host, SWIPE_CANCEL, 0.0, 0.0));
    assert_eq!(recorded(), vec![started_left(), BackEvent::Cancelled]);
    framebind_host_destroy(host);
}

#[test]
fn a_settled_back_wants_no_frame() {
    let (host, mut clock) = list_host();
    assert!(framebind_host_back(host, BACK_INVOKED, 0.0, EDGE_NONE));
    settle(host, &mut clock);
    assert!(!framebind_host_can_go_back(host), "the page went back");
    assert!(
        !framebind_host_frame(host, clock.next()),
        "no frame at rest"
    );
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "no timer");
    assert!(!frame_due(host), "no frame due");
    framebind_host_destroy(host);
}

#[test]
fn a_settled_edge_swipe_wants_no_frame() {
    let (host, mut clock) = list_host();
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(swipe(host, SWIPE_MOVE, 500.0, 0.0));
    assert!(swipe(host, SWIPE_END, 0.0, 0.0));
    settle(host, &mut clock);
    assert!(!framebind_host_can_go_back(host), "the swipe went back");
    assert!(
        !framebind_host_frame(host, clock.next()),
        "no frame at rest"
    );
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "no timer");
    assert!(!frame_due(host), "no frame due");
    framebind_host_destroy(host);
}

#[test]
fn a_cancel_gets_through_whatever_its_values() {
    let (host, _clock) = recorder_host();
    assert!(swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert!(swipe(host, SWIPE_CANCEL, f32::NAN, f32::INFINITY));
    assert_eq!(recorded(), vec![started_left(), BackEvent::Cancelled]);
    framebind_host_destroy(host);
}
