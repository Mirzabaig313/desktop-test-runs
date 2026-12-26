use std::sync::Arc;

use framebind_core::{ScrollInput, ScrollInputPhase};
use framebind_host::host::Log;
use framebind_host::testing::{lines, recording_log};

use super::*;

#[cfg(target_os = "windows")]
mod handler;

const MS: i64 = 1_000_000;

/// One `Update`'s news.
fn news(status: Option<Status>, y_px: Option<f32>) -> ManipulationNews {
    ManipulationNews {
        status,
        transform: y_px.map(|y_px| (0.0, y_px)),
    }
}

fn running(y_px: Option<f32>) -> ManipulationNews {
    news(Some(Status::Running), y_px)
}

fn moved(y_px: f32) -> ManipulationNews {
    news(None, Some(y_px))
}

fn ready() -> ManipulationNews {
    news(Some(Status::of(5)), None)
}

/// Every scroll input the news makes, each at its time.
fn feed(manipulation: &mut Manipulation, all: &[(i64, ManipulationNews)]) -> Vec<ScrollInput> {
    all.iter()
        .flat_map(|&(time_ns, news)| manipulation.step(news, time_ns).iter().collect::<Vec<_>>())
        .collect()
}

/// A contact at (40, 30) with the viewport at the centre 0.
fn started() -> Manipulation {
    let mut manipulation = Manipulation::new();
    manipulation.contact((40.0, 30.0), 0, Some((0.0, 0.0)));
    manipulation
}

fn phases(scrolls: &[ScrollInput]) -> Vec<ScrollInputPhase> {
    scrolls.iter().map(|scroll| scroll.phase).collect()
}

#[test]
fn running_is_begin_and_ready_is_end() {
    let mut manipulation = started();
    let scrolls = feed(
        &mut manipulation,
        &[
            (0, running(None)),
            (16 * MS, moved(12.0)),
            (32 * MS, ready()),
        ],
    );
    assert!(matches!(
        phases(&scrolls).as_slice(),
        [
            ScrollInputPhase::Begin,
            ScrollInputPhase::Update,
            ScrollInputPhase::End { .. }
        ]
    ));
    assert_eq!(
        (scrolls[0].x_px, scrolls[0].y_px),
        (40.0, 30.0),
        "at the contact"
    );
    assert_eq!(scrolls[0].dy_px, 12.0, "the Begin carries the first move");
    assert!(!manipulation.is_pumping(), "the pump stops at the end");
}

#[test]
fn the_first_move_is_told_from_the_centre() {
    let mut manipulation = started();
    let scrolls = feed(&mut manipulation, &[(0, running(Some(7.0)))]);
    assert_eq!(
        phases(&scrolls),
        [ScrollInputPhase::Begin, ScrollInputPhase::Update]
    );
    assert_eq!(
        scrolls[1].dy_px, 7.0,
        "the move past the pan threshold is told"
    );
}

#[test]
fn a_last_move_and_ready_in_one_update_end_after_the_move() {
    let mut manipulation = started();
    let scrolls = feed(
        &mut manipulation,
        &[
            (0, running(Some(5.0))),
            (16 * MS, news(Some(Status::Idle), Some(9.0))),
        ],
    );
    assert!(matches!(
        phases(&scrolls).as_slice(),
        [
            ScrollInputPhase::Begin,
            ScrollInputPhase::Update,
            ScrollInputPhase::Update,
            ScrollInputPhase::End { .. }
        ]
    ));
}

#[test]
fn a_status_with_no_move_tells_nothing() {
    let mut manipulation = started();
    let scrolls = feed(&mut manipulation, &[(0, running(None)), (5 * MS, ready())]);
    assert!(scrolls.is_empty(), "no Begin was told, so no End");
}

#[test]
fn a_transform_change_is_an_update_in_px() {
    let mut manipulation = Manipulation::new();
    manipulation.contact((0.0, 0.0), 0, Some((100.0, -50.0)));
    let scrolls = feed(
        &mut manipulation,
        &[
            (0, running(None)),
            (16 * MS, news(None, Some(-40.0)).with_x(103.0)),
            (32 * MS, news(None, Some(-42.0)).with_x(103.5)),
        ],
    );
    let updates: Vec<_> = scrolls
        .iter()
        .filter(|scroll| scroll.phase == ScrollInputPhase::Update)
        .map(|scroll| (scroll.dx_px, scroll.dy_px, scroll.time_ns))
        .collect();
    assert_eq!(updates, [(3.0, 10.0, 16 * MS), (0.5, -2.0, 32 * MS)]);
}

impl ManipulationNews {
    fn with_x(mut self, x_px: f32) -> ManipulationNews {
        self.transform = self.transform.map(|(_, y_px)| (x_px, y_px));
        self
    }
}

#[test]
fn a_reset_never_shows_as_a_move() {
    let mut manipulation = started();
    let mut scrolls = feed(
        &mut manipulation,
        &[(0, running(Some(10.0))), (16 * MS, ready())],
    );
    // The viewport goes back to the centre, whose transform reads 0 again, and a late jump of the
    // reset comes before the next run.
    manipulation.rebase(Some((0.0, 0.0)));
    manipulation.contact((40.0, 30.0), 100 * MS, Some((0.0, 0.0)));
    scrolls.extend(feed(
        &mut manipulation,
        &[
            (100 * MS, moved(-3_000.0)),
            (116 * MS, running(Some(-2_996.0))),
        ],
    ));
    let moves: Vec<_> = scrolls
        .iter()
        .filter(|scroll| scroll.phase == ScrollInputPhase::Update)
        .map(|scroll| scroll.dy_px)
        .collect();
    assert_eq!(
        moves,
        [10.0, 4.0],
        "the jump is where the content is, not a move"
    );
}

#[test]
fn the_end_carries_the_measured_velocity() {
    let mut manipulation = started();
    let mut all = vec![(0, running(None))];
    // 50 px each 10 ms for 100 ms, then 10 px each 10 ms: only the last 100 ms count, 1,000 px/s.
    for step in 1..=20_i64 {
        let y = if step <= 10 {
            50.0 * step as f32
        } else {
            500.0 + 10.0 * (step - 10) as f32
        };
        all.push((step * 10 * MS, moved(y)));
    }
    all.push((200 * MS, ready()));
    let scrolls = feed(&mut manipulation, &all);
    let Some(ScrollInputPhase::End { velocity }) = scrolls.last().map(|scroll| scroll.phase) else {
        panic!("no end: {scrolls:?}");
    };
    assert!((velocity[1] - 1_000.0).abs() < 1.0, "{velocity:?}");
    assert_eq!(velocity[0], 0.0);
}

#[test]
fn fingers_that_rested_end_with_no_velocity() {
    let mut manipulation = started();
    let scrolls = feed(
        &mut manipulation,
        &[
            (0, running(None)),
            (10 * MS, moved(10.0)),
            (20 * MS, moved(20.0)),
            (500 * MS, ready()),
        ],
    );
    let end = scrolls.last().map(|scroll| scroll.phase);
    assert_eq!(end, Some(ScrollInputPhase::End { velocity: [0.0; 2] }));
}

#[test]
fn a_non_finite_transform_is_refused() {
    let mut manipulation = started();
    let scrolls = feed(
        &mut manipulation,
        &[
            (0, running(None)),
            (5 * MS, news(None, Some(4.0)).with_x(f32::NAN)),
            (6 * MS, moved(f32::INFINITY)),
            (7 * MS, moved(2.0 * CONTENT_SIDE_PX as f32)),
            (8 * MS, moved(4.0)),
        ],
    );
    let moves: Vec<_> = scrolls
        .iter()
        .filter(|scroll| scroll.phase == ScrollInputPhase::Update)
        .map(|scroll| scroll.dy_px)
        .collect();
    assert_eq!(moves, [4.0], "only the last, from the centre");
}

#[test]
fn an_unknown_status_is_no_running_one() {
    assert_eq!(Status::of(3), Status::Running);
    for value in [-1, 0, 1, 2, 4, 5, 6, 7, i32::MAX] {
        assert_eq!(Status::of(value), Status::Idle, "{value}");
    }
}

#[test]
fn the_pump_stops_after_its_idle_time() {
    let mut manipulation = Manipulation::new();
    assert!(!manipulation.tick_done(0), "no contact, no pump");
    manipulation.contact((0.0, 0.0), 0, None);
    assert!(manipulation.tick_done(MAX_IDLE_PUMP_NS - 1));
    assert!(
        !manipulation.tick_done(MAX_IDLE_PUMP_NS),
        "2 s, whatever the ticks' rate"
    );
    assert!(!manipulation.is_pumping());
}

#[test]
fn the_pump_runs_while_a_manipulation_runs() {
    let mut manipulation = started();
    manipulation.step(running(None), 0);
    for second in 1..10 {
        assert!(manipulation.tick_done(second * 1_000 * MS));
    }
    manipulation.step(ready(), 10_000 * MS);
    assert!(!manipulation.tick_done(10_000 * MS));
}

#[test]
fn a_run_that_rested_long_still_pumps_until_its_idle_time() {
    let mut manipulation = started();
    manipulation.step(running(None), 0);
    assert!(
        manipulation.tick_done(5_000 * MS),
        "running: the clock restarts"
    );
    manipulation.step(news(Some(Status::Idle), None), 5_016 * MS);
    assert!(!manipulation.is_pumping(), "the status read ends it");
}

#[test]
fn a_panic_in_the_manipulation_handler_returns_e_fail() {
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let answer = guarded(&log, || panic!("the callee"));
    assert_eq!(answer, 0x8000_4005_u32.cast_signed(), "E_FAIL");
    assert_eq!(lines(&recorded), ["panic=direct_manipulation"]);
    assert_eq!(guarded(&log, || 0), 0, "S_OK goes through");
}
