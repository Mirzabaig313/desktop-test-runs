//! The glide's edge cases: a `Finished` report behind what shows, the edge
//! hand-over from a late first report or from a frame with no report, `Finished` past an edge,
//! the cap on the speed a throw-back asks the host for, and the spline when the host refuses.

use framebind_core::{
    FlingAxis, FlingConfig, FlingCurve, FlingSample, FlingState, MAX_HOST_FLINGS, SpringConfig,
    create_scope, host_fling,
};

use super::{DECAY, MS, Motion, Scroll, bits, close, fake_speed, fake_travelled, gliding, rig};

/// A scroll with an 800 dp viewport over `content` dp, at `from`, gliding at `v` dp/s on a
/// fling the host took.
fn glide_at(from: f32, content: f32, v: f32) -> Scroll {
    let mut s = Scroll::new(from);
    s.set_sizes(800.0, content);
    assert!(s.fling_with(v, &mut |_| true));
    s
}

/// The fake host's report `ms` into its fling at `v` dp/s.
fn moving(v: f32, ms: f32) -> Option<FlingSample> {
    let at = ms / 1e3;
    let (travelled, speed) = (fake_travelled(v, at), fake_speed(v, at));
    Some(FlingSample::new(
        travelled,
        speed,
        ms as i64 * MS,
        FlingState::Moving,
    ))
}

/// A frame with no report can carry the content past the platform's final distance; the
/// `Finished` report at that distance then ends the glide where it shows, never a step back,
/// and no frame is wanted after it.
#[test]
fn finished_behind_what_shows_ends_where_it_shows() {
    let (mut r, id) = gliding();
    let end = r.host.only_start().1 / DECAY;
    r.host.running.clear();
    r.app
        .report_fling(id, end - 1.0, 100.0, FlingState::Moving, 158 * MS);
    assert!(r.frame_without_reports(158));
    assert!(
        r.frame_without_reports(222),
        "64 ms with no report: on at 100 dp/s"
    );
    let shown = r.offset();
    assert!(shown > 120.0 + end, "past the final distance: {shown}");
    r.app
        .report_fling(id, end, 16.0, FlingState::Finished, 230 * MS);
    assert!(!r.frame_without_reports(230), "it ends");
    assert_eq!(r.offset(), shown, "no step back");
    r.assert_at_rest();
}

/// The platform starts its fling a few ms after the `Up` (probe P2), so a first report that
/// crosses the edge covers less time than the frame: the time left for the spring is what the
/// report's distance and speeds say, not the frame's.
#[test]
fn first_report_past_edge_counts_from_platform_start() {
    // 10 dp before the end (1,000). The frame is 16 ms after the release; the report is 6 ms
    // into the platform's fling, which started 10 ms late.
    let v = 3_000.0;
    let mut s = glide_at(990.0, 1_800.0, v);
    assert!(s.advance(16.0, moving(v, 6.0), &mut |_| false));
    let Motion::Settling {
        edge,
        side,
        v: spring_v,
    } = s.motion
    else {
        panic!("bouncing: {:?}", s.motion);
    };
    assert_eq!((edge, side), (1_000.0, 1.0));
    // Exactly: the fake curve reaches 10 dp at t, at v − 2.15 × 10; the spring then runs to
    // the report's 6 ms.
    let t_ms = -(1.0 - 10.0 * DECAY / v).ln() / DECAY * 1e3;
    let (d, want_v) = SpringConfig::SNAPPY.step(0.0, v - DECAY * 10.0, 6.0 - t_ms);
    assert!(
        close(s.offset, 1_000.0 + d, 0.5),
        "{} vs {}",
        s.offset,
        1_000.0 + d
    );
    assert!(
        close(spring_v, want_v, want_v.abs() * 0.01),
        "{spring_v} vs {want_v}"
    );
}

/// A frame with no new report that carries the glide over the edge hands the last speed to the
/// spring at the crossing, for the rest of the frame.
#[test]
fn frame_without_report_hands_its_speed_to_spring() {
    let v = 3_000.0;
    let mut s = glide_at(900.0, 1_800.0, v);
    let first = moving(v, 16.0);
    assert!(s.advance(16.0, first, &mut |_| false));
    assert!(
        s.advance(40.0, first, &mut |_| false),
        "the same report: none new"
    );
    let Motion::Settling {
        edge,
        side,
        v: spring_v,
    } = s.motion
    else {
        panic!("bouncing: {:?}", s.motion);
    };
    assert_eq!((edge, side), (1_000.0, 1.0));
    let (d1, v1) = (fake_travelled(v, 0.016), fake_speed(v, 0.016));
    let left = 40.0 - (100.0 - d1) / v1 * 1e3;
    let (d, want_v) = SpringConfig::SNAPPY.step(0.0, v1, left);
    assert!(
        close(s.offset, 1_000.0 + d, 0.05),
        "{} vs {}",
        s.offset,
        1_000.0 + d
    );
    assert!(
        close(spring_v, want_v, want_v.abs() * 1e-3),
        "{spring_v} vs {want_v}"
    );
}

/// A `Finished` report past an edge bounces, as a crossing does, and settles at the edge.
#[test]
fn finished_past_an_edge_bounces() {
    let v = 3_000.0;
    let mut s = glide_at(900.0, 1_800.0, v);
    assert!(s.advance(16.0, moving(v, 16.0), &mut |_| false));
    let finished = FlingSample::new(150.0, 16.0, 32 * MS, FlingState::Finished);
    assert!(
        s.advance(16.0, Some(finished), &mut |_| false),
        "the bounce goes on"
    );
    assert!(
        matches!(s.motion, Motion::Settling { edge, side, .. } if edge == 1_000.0 && side == 1.0),
        "{:?}",
        s.motion
    );
    assert!(s.offset > 1_000.0, "past the end: {}", s.offset);
    let mut frames = 0;
    while s.step(16.0) {
        frames += 1;
        assert!(frames < 200, "it settles");
    }
    assert_eq!(s.offset, 1_000.0);
}

/// A bounce thrown back into the content asks the host for at most the config's maximum
/// speed, as a release does. (On the spline the throw-back keeps its speed, as before:
/// `the_spline_throw_back_is_unchanged` pins it.)
#[test]
fn the_throw_back_asks_the_host_for_at_most_the_max_speed() {
    let mut s = Scroll::new(500.0);
    s.set_sizes(800.0, 1_800.0);
    s.drag_start(0.0);
    let config = FlingConfig::new(FlingCurve::Host, 20.0, 3_000.0);
    assert!(!s.release_with(0.0, config, &mut |_| false), "held still");
    // 10 dp past the end, pushed back in at 20,000 dp/s.
    s.offset = 1_010.0;
    s.motion = Motion::Settling {
        edge: 1_000.0,
        side: 1.0,
        v: -20_000.0,
    };
    let mut asked = None;
    let thrown = s.advance(8.0, None, &mut |speed| {
        asked = Some(speed);
        true
    });
    assert!(thrown && s.gliding(), "{:?}", s.motion);
    assert_eq!(asked, Some(3_000.0));
}

/// A fling the host refuses (all its slots busy with other flings) runs on the spline, frame by
/// frame as under the default config.
#[test]
fn a_fling_the_host_refuses_runs_on_the_spline() {
    let mut on_spline = rig(200, false);
    let mut r = rig(200, false);
    r.host_flings();
    r.app.update(|| {
        create_scope(None).run(|| {
            for _ in 0..MAX_HOST_FLINGS {
                assert!(host_fling().start(1_000.0, FlingAxis::Vertical));
            }
        });
    });
    r.drain(0);
    assert_eq!(r.host.starts.len(), MAX_HOST_FLINGS);
    on_spline.flick(600.0, 30.0, 100);
    r.flick(600.0, 30.0, 100);
    assert_eq!(r.host.starts.len(), MAX_HOST_FLINGS, "the ninth is refused");
    let (want, got) = (on_spline.run(8), r.run(8));
    assert!(want.len() > 10, "it flings");
    assert_eq!(bits(&got), bits(&want), "{got:?}");
}
