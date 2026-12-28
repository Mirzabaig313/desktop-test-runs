//! A capture of the screen, through the exports.

use framebind_host::CaptureHiding;

use super::background::{app_update, returned, wait_until_committed};
use super::*;
use crate::codes::{
    COVER_ATTACH, COVER_CAPTURED, COVER_EVENT_ACTIVE, COVER_EVENT_BACKGROUND, COVER_EVENT_FRAME,
    COVER_EVENT_INACTIVE, COVER_UP,
};

/// The glyphs of the first frame after a capture started, and the cover's answer.
fn captured(hiding: CaptureHiding) -> (usize, i32) {
    APP_MODE.set(AppMode::Hides(hiding));
    let host = new_host();
    APP_MODE.set(AppMode::Declared);
    let (fake, probe) = FakeBackend::new();
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    framebind_host_frame(host, FRAME_NS);
    let before = probe.drawn.recv_timeout(WAIT).expect("a frame");
    assert_eq!(before.glyphs, 4, "the code shows");
    take_lines();
    assert!(framebind_host_set_captured(host, true));
    assert!(!framebind_host_set_captured(host, true), "no change");
    assert_eq!(lines_of(LOG_INFO), ["screen_captured=true"]);
    framebind_host_frame(host, 2 * FRAME_NS);
    let next = probe.drawn.recv_timeout(WAIT).ok();
    let cover = framebind_host_cover(host, COVER_EVENT_FRAME, true);
    assert!(framebind_host_set_captured(host, false));
    assert_eq!(framebind_host_cover(host, COVER_EVENT_FRAME, true), 0);
    framebind_host_destroy(host);
    (next.map_or(before.glyphs, |frame| frame.glyphs), cover)
}

#[test]
fn a_capture_hides_what_the_app_chose() {
    assert_eq!(captured(CaptureHiding::Secrets), (0, 0));
    let covered = COVER_UP | COVER_CAPTURED;
    assert_eq!(captured(CaptureHiding::App), (0, covered));
    assert_eq!(captured(CaptureHiding::Nothing), (4, 0));
}

/// After one frame. With `panics` the app's own code panics on a capture.
pub(super) fn host_that(
    hiding: CaptureHiding,
    panics: bool,
    fake: FakeBackend,
    probe: &Probe,
) -> i64 {
    APP_MODE.set(if panics {
        AppMode::PanicsInCapture(hiding)
    } else {
        AppMode::Hides(hiding)
    });
    let host = new_host();
    APP_MODE.set(AppMode::Declared);
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    framebind_host_frame(host, FRAME_NS);
    let first = probe.drawn.recv_timeout(WAIT).expect("a frame");
    assert_eq!(first.glyphs, 4, "the code shows");
    host
}

#[test]
fn a_panic_in_the_app_stops_no_hiding() {
    for (hiding, cover) in [
        (CaptureHiding::Secrets, 0),
        (CaptureHiding::App, COVER_UP | COVER_CAPTURED),
    ] {
        let (fake, probe) = FakeBackend::new();
        let host = host_that(hiding, true, fake, &probe);
        take_lines();
        let told = with_process_sink(record, || framebind_host_set_captured(host, true));
        assert!(told, "{hiding:?}");
        assert_eq!(lines_of(LOG_ERROR), ["panic=framebind_host_set_captured"]);
        let owed = host_of(host).expect("a live host").owes_a_frame();
        assert!(owed, "a frame is wanted whatever the app does");
        assert_eq!(framebind_host_cover(host, COVER_EVENT_FRAME, true), cover);
        framebind_host_frame(host, 2 * FRAME_NS);
        let next = probe.drawn.recv_timeout(WAIT).expect("a masked frame");
        assert_eq!(next.glyphs, 0);
        framebind_host_destroy(host);
    }
}

/// A recording started from Control Centre. The app itself asks for no frame.
#[test]
fn a_capture_under_the_cover_shows_masked_frames_only() {
    let (fake, probe) = FakeBackend::new();
    let host = host_that(CaptureHiding::Secrets, false, fake, &probe);
    let cover = |event| framebind_host_cover(host, event, true);
    assert_eq!(cover(COVER_EVENT_INACTIVE), COVER_UP);
    assert!(framebind_host_set_captured(host, true));
    assert_eq!(cover(COVER_EVENT_ACTIVE), COVER_UP, "the old page may show");
    let started = std::time::Instant::now();
    let (mut now, mut masked) = (2 * FRAME_NS, 0);
    while framebind_host_frame(host, now) {
        assert_eq!(cover(COVER_EVENT_FRAME), COVER_UP);
        assert!(started.elapsed() < WAIT, "it ends");
        now += 1;
        std::thread::yield_now();
    }
    assert_eq!(cover(COVER_EVENT_FRAME), 0);
    assert!(
        now < 2 * FRAME_NS + crate::cover::MAX_MASKING_NS,
        "by the frames"
    );
    while let Ok(frame) = probe.drawn.try_recv() {
        assert_eq!(frame.glyphs, 0);
        masked += 1;
    }
    assert!(masked >= 2, "{masked}");
    assert!(!framebind_host_frame(host, now), "at rest again");
    framebind_host_destroy(host);
}

/// Its timer panics before the paint.
pub(super) fn lose_next_frame(host: i64) {
    app_update(host, || {
        framebind_core::after(0, || panic!("the app's mistake"));
    });
}

#[test]
fn a_frame_lost_as_a_capture_starts_leaves_no_secret() {
    let (fake, probe) = FakeBackend::new();
    let host = host_that(CaptureHiding::Secrets, false, fake, &probe);
    assert!(framebind_host_set_captured(host, true));
    lose_next_frame(host);
    assert!(!framebind_host_frame(host, 2 * FRAME_NS), "it panics");
    let blank = probe.drawn.recv_timeout(WAIT).expect("an empty page");
    assert_eq!((blank.glyphs, blank.quads.len()), (0, 0));
    assert_eq!(framebind_host_cover(host, COVER_EVENT_FRAME, true), 0);
    assert_eq!(
        framebind_host_next_deadline_ns(host),
        2 * FRAME_NS,
        "at once"
    );
    framebind_host_frame(host, 3 * FRAME_NS);
    let page = probe.drawn.recv_timeout(WAIT).expect("the app's page");
    assert_eq!((page.glyphs, page.quads.len()), (0, 1), "the plain shape");
    framebind_host_destroy(host);
}

/// No frame wants a next one, so the end of the wait has to be a deadline.
#[test]
fn an_app_that_panics_under_the_cover_is_not_locked_out() {
    let (fake, probe) = FakeBackend::new();
    let host = host_that(CaptureHiding::Secrets, false, fake, &probe);
    let cover = |event| framebind_host_cover(host, event, true);
    assert_eq!(cover(COVER_EVENT_INACTIVE), COVER_UP);
    assert!(framebind_host_set_captured(host, true));
    assert_eq!(cover(COVER_EVENT_ACTIVE), COVER_UP);
    for n in [2, 3] {
        lose_next_frame(host);
        assert!(!framebind_host_frame(host, n * FRAME_NS), "it panics");
        assert_eq!(cover(COVER_EVENT_FRAME), COVER_UP);
    }
    let end = 2 * FRAME_NS + crate::cover::MAX_MASKING_NS;
    assert_eq!(framebind_host_next_deadline_ns(host), end);
    lose_next_frame(host);
    framebind_host_frame(host, end);
    assert_eq!(cover(COVER_EVENT_FRAME), 0);
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "at rest");
    let blank = probe.drawn.recv_timeout(WAIT).expect("an empty page");
    assert_eq!(blank.glyphs, 0);
    framebind_host_destroy(host);
}

#[test]
fn the_wait_for_masked_frames_wakes_no_app_in_the_background() {
    let (fake, probe) = FakeBackend::new();
    let host = host_that(CaptureHiding::Secrets, false, fake, &probe);
    framebind_host_cover(host, COVER_EVENT_INACTIVE, true);
    assert!(framebind_host_set_captured(host, true));
    framebind_host_frame(host, 2 * FRAME_NS);
    assert!(framebind_host_next_deadline_ns(host) >= 0);
    framebind_host_cover(host, COVER_EVENT_BACKGROUND, true);
    framebind_host_enter_background(host);
    assert_eq!(framebind_host_next_deadline_ns(host), -1);
    framebind_host_destroy(host);
}

/// The renderer is refused as the first masked frame comes.
#[test]
fn a_renderer_that_stops_as_a_capture_starts_is_covered() {
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![
        Ok(()),
        Err(framebind_render::backend::RenderError::SurfaceLost),
    ];
    let host = host_that(CaptureHiding::Secrets, false, fake, &probe);
    wait_until_committed(host);
    let cover = || framebind_host_cover(host, COVER_EVENT_FRAME, false);
    assert_eq!(cover(), 0);
    assert!(framebind_host_set_captured(host, true));
    framebind_host_frame(host, 2 * FRAME_NS);
    probe.dropped.recv_timeout(WAIT).expect("it stopped");
    assert_eq!(cover(), COVER_UP | COVER_ATTACH);
    let (fake, probe) = FakeBackend::new();
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    assert_eq!(cover(), COVER_UP);
    let mut now = 3 * FRAME_NS;
    while framebind_host_frame(host, now) {
        wait_until_committed(host);
        now += 1;
        assert!(now < 3 * FRAME_NS + 20, "it ends");
    }
    assert_eq!(cover(), 0);
    while let Ok(frame) = probe.drawn.try_recv() {
        assert_eq!(frame.glyphs, 0);
    }
    framebind_host_destroy(host);
}

/// Only a new renderer or the end of the capture ends the cover, so no frame is asked for.
#[test]
fn a_cover_with_no_end_asks_for_no_frames() {
    let refused = || Err(framebind_render::backend::RenderError::SurfaceLost);
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Ok(()), refused()];
    let host = host_that(CaptureHiding::Secrets, false, fake, &probe);
    wait_until_committed(host);
    let cover = |event| framebind_host_cover(host, event, true);
    assert_eq!(cover(COVER_EVENT_FRAME), 0);
    let attach = |fake| {
        host_of(host)
            .expect("a live host")
            .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    };
    assert!(framebind_host_set_captured(host, true));
    framebind_host_frame(host, 2 * FRAME_NS);
    probe.dropped.recv_timeout(WAIT).expect("it stopped");
    assert_eq!(cover(COVER_EVENT_FRAME), COVER_UP | COVER_ATTACH);
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![refused()];
    attach(fake);
    framebind_host_frame(host, 3 * FRAME_NS);
    probe.dropped.recv_timeout(WAIT).expect("it stopped too");
    // The first frame after the stop may be one the app still owed.
    framebind_host_frame(host, 4 * FRAME_NS);
    for n in 5..8 {
        assert!(!framebind_host_frame(host, n * FRAME_NS), "frame {n}");
        assert_eq!(cover(COVER_EVENT_FRAME), COVER_UP, "it stays");
        assert_eq!(framebind_host_next_deadline_ns(host), -1, "at rest");
    }
    assert_eq!(cover(COVER_EVENT_ACTIVE), COVER_UP | COVER_ATTACH);
    let (fake, _probe) = FakeBackend::new();
    attach(fake);
    let mut now = 8 * FRAME_NS;
    while framebind_host_frame(host, now) {
        wait_until_committed(host);
        now += 1;
        assert!(now < 8 * FRAME_NS + 20, "it ends");
    }
    assert_eq!(cover(COVER_EVENT_FRAME), 0);
    framebind_host_destroy(host);
}

/// Without a secret on the layer there is nothing to cover.
#[test]
fn a_renderer_that_stops_over_a_masked_page_is_not_covered() {
    let refused = || Err(framebind_render::backend::RenderError::SurfaceLost);
    for (results, covered) in [
        (vec![Ok(()), Ok(()), refused()], false),
        (vec![Ok(()), refused()], true),
    ] {
        let (mut fake, probe) = FakeBackend::new();
        fake.results = results;
        let host = host_that(CaptureHiding::Secrets, false, fake, &probe);
        wait_until_committed(host);
        let cover = || framebind_host_cover(host, COVER_EVENT_FRAME, true);
        assert_eq!(cover(), 0);
        assert!(framebind_host_set_captured(host, true));
        framebind_host_frame(host, 2 * FRAME_NS);
        if !covered {
            wait_until_committed(host);
            {
                let mut held = host_of(host).expect("a live host");
                let (app, due) = held.core_mut().app_and_frame_due();
                app.repaint_all();
                *due = true;
            }
            framebind_host_frame(host, 3 * FRAME_NS);
        }
        probe.dropped.recv_timeout(WAIT).expect("it stopped");
        let up = if covered { COVER_UP } else { 0 };
        assert_eq!(cover(), up | COVER_ATTACH);
        framebind_host_destroy(host);
    }
}

#[test]
fn an_opt_out_leaves_the_capture_s_cover() {
    for (hiding, cover) in [
        (CaptureHiding::App, COVER_UP | COVER_CAPTURED),
        (CaptureHiding::Secrets, 0),
    ] {
        let (fake, probe) = FakeBackend::new();
        let host = host_that(hiding, false, fake, &probe);
        let tell = |event| framebind_host_cover(host, event, false);
        assert!(framebind_host_set_captured(host, true));
        framebind_host_frame(host, 2 * FRAME_NS);
        wait_until_committed(host);
        assert_eq!(tell(COVER_EVENT_FRAME), cover, "{hiding:?}");
        // Long enough for the old page to be off the display.
        super::background::time_goes_by(host, 2 * crate::cover::LINGERS);
        for event in [COVER_EVENT_INACTIVE, COVER_EVENT_BACKGROUND] {
            assert_eq!(tell(event), cover, "{hiding:?}");
        }
        assert_eq!(framebind_host_enter_background(host), cover == 0);
        let (fake, _new) = FakeBackend::new();
        returned(host, fake);
        assert_eq!(tell(COVER_EVENT_ACTIVE), cover);
        framebind_host_destroy(host);
    }
}

#[test]
fn a_capture_heard_of_while_away_holds_for_the_return() {
    for starts in [true, false] {
        let (fake, probe) = FakeBackend::new();
        let host = host_that(CaptureHiding::Secrets, false, fake, &probe);
        let tell = |event| framebind_host_cover(host, event, true);
        assert_eq!(tell(COVER_EVENT_FRAME), 0);
        if !starts {
            assert!(framebind_host_set_captured(host, true));
            framebind_host_frame(host, 2 * FRAME_NS);
        }
        assert_eq!(tell(COVER_EVENT_BACKGROUND), COVER_UP);
        let covers = !framebind_host_enter_background(host);
        assert!(covers, "the glass showed the secret a moment ago");
        let handed = framebind_host_submitted_frames(host);
        assert!(framebind_host_set_captured(host, starts));
        assert_eq!(tell(COVER_EVENT_FRAME), COVER_UP);
        assert!(!framebind_host_frame(host, 3 * FRAME_NS), "none while away");
        assert_eq!(framebind_host_submitted_frames(host), handed);
        let (fake, probe) = FakeBackend::new();
        returned(host, fake);
        let first = probe.drawn.recv_timeout(WAIT).expect("a frame");
        assert_eq!(first.glyphs, if starts { 0 } else { 4 });
        assert_eq!(tell(COVER_EVENT_ACTIVE), 0, "nothing is waited for");
        framebind_host_destroy(host);
    }
}

#[test]
fn a_capture_with_no_frames_locks_nobody_out() {
    let host = new_host();
    let cover = |event| framebind_host_cover(host, event, true);
    assert_eq!(cover(COVER_EVENT_INACTIVE), COVER_UP);
    assert!(framebind_host_set_captured(host, true));
    assert_eq!(cover(COVER_EVENT_ACTIVE), COVER_UP);
    assert!(framebind_host_frame(host, FRAME_NS), "it asks on");
    let end = FRAME_NS + crate::cover::MAX_MASKING_NS;
    assert!(!framebind_host_frame(host, end));
    assert_eq!(cover(COVER_EVENT_FRAME), 0);
    framebind_host_destroy(host);
}
