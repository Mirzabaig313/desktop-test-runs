//! The app changes what a capture hides while it runs, through the exports.

use framebind_host::CaptureHiding;

use super::background::{app_update, returned, time_goes_by, wait_until_committed};
use super::capture::{host_that, lose_next_frame};
use super::*;
use crate::codes::{
    COVER_ATTACH, COVER_CAPTURED, COVER_EVENT_ACTIVE, COVER_EVENT_BACKGROUND, COVER_EVENT_FRAME,
    COVER_EVENT_INACTIVE, COVER_UP,
};

const COVERED: i32 = COVER_UP | COVER_CAPTURED;

fn choice() -> Signal<CaptureHiding> {
    CODE_ENV.get().expect("the app was built").hide_in_capture
}

/// From a handler of the app's own.
fn choose(host: i64, hiding: CaptureHiding) {
    app_update(host, || choice().set(hiding));
}

/// The cover's answer after a frame, for an app that opted out of the inactive scene's cover.
fn cover(host: i64) -> i32 {
    framebind_host_cover(host, COVER_EVENT_FRAME, false)
}

/// Draws until nothing asks for a frame. Returns the glyphs of each frame and the cover's answer
/// after each.
fn draw_all(host: i64, probe: &Probe, now: &mut i64) -> (Vec<usize>, Vec<i32>) {
    let (mut glyphs, mut covers) = (Vec::new(), Vec::new());
    let end = *now + 50;
    loop {
        *now += 1;
        assert!(*now < end, "it ends");
        let wanted = framebind_host_frame(host, *now);
        wait_until_committed(host);
        while let Ok(frame) = probe.drawn.try_recv() {
            glyphs.push(frame.glyphs);
        }
        covers.push(cover(host));
        if !wanted {
            return (glyphs, covers);
        }
    }
}

#[test]
fn the_cover_comes_and_goes_with_the_choice() {
    let (fake, probe) = FakeBackend::new();
    let host = host_that(CaptureHiding::Nothing, false, fake, &probe);
    let mut now = 2 * FRAME_NS;
    let mut step = |hiding| {
        choose(host, hiding);
        draw_all(host, &probe, &mut now)
    };
    assert!(framebind_host_set_captured(host, true));
    assert_eq!(step(CaptureHiding::Nothing), (vec![], vec![0]));
    assert_eq!(step(CaptureHiding::App), (vec![0], vec![COVERED]));
    let (glyphs, covers) = step(CaptureHiding::Secrets);
    assert!(glyphs.iter().all(|glyphs| *glyphs == 0), "{glyphs:?}");
    assert_eq!(covers.first(), Some(&COVER_UP), "until the page shows");
    assert_eq!(covers.last(), Some(&0));
    assert_eq!(step(CaptureHiding::Secrets), (vec![], vec![0]), "again");
    assert_eq!(step(CaptureHiding::Nothing), (vec![], vec![0]), "it waits");
    assert_eq!(step(CaptureHiding::App), (vec![0], vec![COVERED]));
    let (glyphs, covers) = step(CaptureHiding::Nothing);
    assert!(glyphs.iter().all(|glyphs| *glyphs == 0), "{glyphs:?}");
    assert_eq!(covers.last(), Some(&0), "the cover goes, the secrets stay");
    assert!(framebind_host_set_captured(host, false));
    assert_eq!(draw_all(host, &probe, &mut now), (vec![4], vec![0]));
    framebind_host_destroy(host);
}

#[test]
fn a_choice_under_the_cover_shows_masked_frames_only() {
    let (fake, probe) = FakeBackend::new();
    let host = host_that(CaptureHiding::Nothing, false, fake, &probe);
    assert!(framebind_host_set_captured(host, true));
    let mut now = 2 * FRAME_NS;
    draw_all(host, &probe, &mut now);
    let tell = |event| framebind_host_cover(host, event, true);
    assert_eq!(tell(COVER_EVENT_INACTIVE), COVER_UP);
    choose(host, CaptureHiding::Secrets);
    assert_eq!(tell(COVER_EVENT_ACTIVE), COVER_UP, "the old page may show");
    let (glyphs, covers) = draw_all(host, &probe, &mut now);
    assert!(glyphs.len() >= 2 && glyphs.iter().all(|glyphs| *glyphs == 0));
    assert_eq!(covers.last(), Some(&0));
    framebind_host_destroy(host);
}

/// The timer that chooses fires in the frame that then hides.
#[test]
fn a_timer_s_choice_covers_after_its_own_frame() {
    let (fake, probe) = FakeBackend::new();
    let host = host_that(CaptureHiding::Nothing, false, fake, &probe);
    assert!(framebind_host_set_captured(host, true));
    let mut now = 2 * FRAME_NS;
    draw_all(host, &probe, &mut now);
    let chosen = choice();
    app_update(host, || {
        framebind_core::after(0, move || chosen.set(CaptureHiding::App));
    });
    let (glyphs, covers) = draw_all(host, &probe, &mut now);
    assert_eq!((glyphs, covers), (vec![0], vec![COVERED]));
    framebind_host_destroy(host);
}

#[test]
fn a_frame_lost_after_a_choice_leaves_no_secret() {
    for hiding in [CaptureHiding::Secrets, CaptureHiding::App] {
        let (fake, probe) = FakeBackend::new();
        let host = host_that(CaptureHiding::Nothing, false, fake, &probe);
        assert!(framebind_host_set_captured(host, true));
        let mut now = 2 * FRAME_NS;
        draw_all(host, &probe, &mut now);
        choose(host, hiding);
        lose_next_frame(host);
        now += 1;
        assert!(!framebind_host_frame(host, now), "it panics");
        let blank = probe.drawn.recv_timeout(WAIT).expect("an empty page");
        assert_eq!((blank.glyphs, blank.quads.len()), (0, 0));
        let up = if hiding == CaptureHiding::App {
            COVERED
        } else {
            0
        };
        assert_eq!(cover(host), up, "{hiding:?}");
        framebind_host_destroy(host);
    }
}

/// The call answers "no frame", so the deadline has to ask for one.
#[test]
fn a_panic_after_a_choice_still_brings_the_frame() {
    let (fake, probe) = FakeBackend::new();
    let host = host_that(CaptureHiding::Nothing, false, fake, &probe);
    assert!(framebind_host_set_captured(host, true));
    let mut now = 2 * FRAME_NS;
    draw_all(host, &probe, &mut now);
    // Past the extra frames of a new layer.
    now += 1_000_000_000;
    draw_all(host, &probe, &mut now);
    now += 1_000_000_000;
    draw_all(host, &probe, &mut now);
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "at rest");
    let ran = catch_unwind(AssertUnwindSafe(|| {
        app_update(host, || {
            choice().set(CaptureHiding::Secrets);
            panic!("the app's mistake");
        });
    }));
    assert!(ran.is_err());
    let due = framebind_host_next_deadline_ns(host);
    assert!((0..=now).contains(&due), "at once: {due}");
    assert_eq!(draw_all(host, &probe, &mut now).0, [0]);
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "once");
    framebind_host_destroy(host);
}

/// Nothing can be drawn over the old page, so the cover has to come, and only a frame that is asked
/// for brings it.
#[test]
fn a_choice_over_a_stopped_renderer_is_covered() {
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![
        Ok(()),
        Err(framebind_render::backend::RenderError::SurfaceLost),
    ];
    let host = host_that(CaptureHiding::Nothing, false, fake, &probe);
    wait_until_committed(host);
    assert!(framebind_host_set_captured(host, true));
    {
        let mut held = host_of(host).expect("a live host");
        let (app, due) = held.core_mut().app_and_frame_due();
        app.repaint_all();
        *due = true;
    }
    framebind_host_frame(host, 2 * FRAME_NS);
    probe.dropped.recv_timeout(WAIT).expect("it stopped");
    framebind_host_frame(host, 3 * FRAME_NS);
    assert_eq!(cover(host), COVER_ATTACH, "the app hides nothing");
    assert_eq!(framebind_host_next_deadline_ns(host), -1);
    choose(host, CaptureHiding::Secrets);
    assert!(framebind_host_next_deadline_ns(host) >= 0, "at once");
    framebind_host_frame(host, 4 * FRAME_NS);
    assert_eq!(cover(host), COVER_UP | COVER_ATTACH);
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "at rest again");
    framebind_host_destroy(host);
}

#[test]
fn a_choice_made_while_away_holds_for_the_return() {
    for (hiding, up) in [(CaptureHiding::Secrets, 0), (CaptureHiding::App, COVERED)] {
        let (fake, probe) = FakeBackend::new();
        let host = host_that(CaptureHiding::Nothing, false, fake, &probe);
        let tell = |event| framebind_host_cover(host, event, true);
        assert!(framebind_host_set_captured(host, true));
        assert_eq!(tell(COVER_EVENT_BACKGROUND), COVER_UP);
        framebind_host_enter_background(host);
        choose(host, hiding);
        assert_eq!(framebind_host_next_deadline_ns(host), -1, "none while away");
        assert_eq!(tell(COVER_EVENT_FRAME) & COVER_UP, COVER_UP);
        let (fake, probe) = FakeBackend::new();
        returned(host, fake);
        let first = probe.drawn.recv_timeout(WAIT).expect("a frame");
        assert_eq!(first.glyphs, 0);
        assert_eq!(tell(COVER_EVENT_ACTIVE), up, "{hiding:?}");
        framebind_host_destroy(host);
    }
}

/// An app that opted out, whose page shows no secret any more, chooses as it hears that it leaves.
#[test]
fn a_choice_made_on_the_way_out_covers_the_picture() {
    for (hiding, covers) in [(CaptureHiding::App, true), (CaptureHiding::Secrets, false)] {
        let (fake, probe) = FakeBackend::new();
        let host = host_that(CaptureHiding::Secrets, false, fake, &probe);
        assert!(framebind_host_set_captured(host, true));
        let mut now = 2 * FRAME_NS;
        draw_all(host, &probe, &mut now);
        time_goes_by(host, 2 * crate::cover::LINGERS);
        let env = CODE_ENV.get().expect("the app was built");
        app_update(host, || {
            effect(move || {
                if !env.foreground.get() {
                    env.hide_in_capture.set(hiding);
                }
            });
        });
        assert_eq!(framebind_host_cover(host, COVER_EVENT_BACKGROUND, false), 0);
        assert_eq!(framebind_host_enter_background(host), !covers, "{hiding:?}");
        framebind_host_destroy(host);
    }
}

/// "Switch it to Nothing, then close the app and open it again", or a scene that is made again.
#[test]
fn a_new_scene_does_not_loosen_a_capture() {
    for (start, glyphs, up) in [
        (CaptureHiding::App, 0, 0),
        (CaptureHiding::Secrets, 0, 0),
        (CaptureHiding::Nothing, 4, 0),
    ] {
        for _ in 0..2 {
            CODE_STORED.set(Some(CaptureHiding::Nothing));
            APP_MODE.set(AppMode::Hides(start));
            let host = new_host();
            APP_MODE.set(AppMode::Declared);
            CODE_STORED.set(None);
            assert!(framebind_host_set_captured(host, true), "at connect");
            let (fake, probe) = FakeBackend::new();
            host_of(host)
                .expect("a live host")
                .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
            framebind_host_frame(host, FRAME_NS);
            let first = probe.drawn.recv_timeout(WAIT).expect("a frame");
            assert_eq!(first.glyphs, glyphs, "{start:?}");
            assert_eq!(cover(host), up, "{start:?}");
            framebind_host_destroy(host);
        }
    }
}

/// The frame that followed the choice is on the glass, so nothing is under a renderer that stops
/// after it but a page without its secrets.
#[test]
fn a_masked_frame_is_not_taken_for_one_with_secrets() {
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![
        Ok(()),
        Ok(()),
        Err(framebind_render::backend::RenderError::SurfaceLost),
    ];
    let host = host_that(CaptureHiding::Nothing, false, fake, &probe);
    wait_until_committed(host);
    assert_eq!(cover(host), 0, "the secret is in sight");
    assert!(framebind_host_set_captured(host, true));
    choose(host, CaptureHiding::Secrets);
    framebind_host_frame(host, 2 * FRAME_NS);
    let masked = probe.drawn.recv_timeout(WAIT).expect("a masked frame");
    assert_eq!(masked.glyphs, 0);
    wait_until_committed(host);
    {
        let mut held = host_of(host).expect("a live host");
        let (app, due) = held.core_mut().app_and_frame_due();
        app.repaint_all();
        *due = true;
    }
    framebind_host_frame(host, 3 * FRAME_NS);
    probe.dropped.recv_timeout(WAIT).expect("it stopped");
    assert_eq!(cover(host), COVER_ATTACH, "no cover over a masked page");
    framebind_host_destroy(host);
}

/// A trip ends no capture. The phone can be handed over as well as looked at.
#[test]
fn a_trip_to_the_background_does_not_loosen_a_capture() {
    let (fake, probe) = FakeBackend::new();
    let host = host_that(CaptureHiding::Secrets, false, fake, &probe);
    assert!(framebind_host_set_captured(host, true));
    framebind_host_cover(host, COVER_EVENT_BACKGROUND, true);
    framebind_host_enter_background(host);
    choose(host, CaptureHiding::Nothing);
    let (fake, probe) = FakeBackend::new();
    returned(host, fake);
    let first = probe.drawn.recv_timeout(WAIT).expect("a frame");
    assert_eq!(first.glyphs, 0);
    framebind_host_destroy(host);
}

/// The settings are read after the first frame of an app that runs in a recording from its start.
#[test]
fn an_app_that_starts_strict_relaxes_when_its_settings_are_read() {
    APP_MODE.set(AppMode::Hides(CaptureHiding::App));
    let host = new_host();
    APP_MODE.set(AppMode::Declared);
    assert!(framebind_host_set_captured(host, true), "before any frame");
    assert_eq!(cover(host), COVERED);
    let (fake, probe) = FakeBackend::new();
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    let mut now = FRAME_NS;
    let (glyphs, covers) = draw_all(host, &probe, &mut now);
    assert!(glyphs.iter().all(|glyphs| *glyphs == 0), "{glyphs:?}");
    assert!(covers.iter().all(|answer| *answer == COVERED));
    choose(host, CaptureHiding::Secrets);
    let (glyphs, covers) = draw_all(host, &probe, &mut now);
    assert!(glyphs.iter().all(|glyphs| *glyphs == 0), "{glyphs:?}");
    assert_eq!(covers.last(), Some(&0));
    framebind_host_destroy(host);
}

#[test]
fn a_choice_after_a_lock_s_wipe_hides_too() {
    let (fake, probe) = FakeBackend::new();
    let host = host_that(CaptureHiding::Nothing, false, fake, &probe);
    assert!(framebind_host_set_captured(host, true));
    let mut now = 2 * FRAME_NS;
    draw_all(host, &probe, &mut now);
    app_update(host, framebind_core::wipe_sensitive);
    choose(host, CaptureHiding::App);
    let (glyphs, covers) = draw_all(host, &probe, &mut now);
    assert!(!glyphs.is_empty() && glyphs.iter().all(|glyphs| *glyphs == 0));
    assert_eq!(covers.last(), Some(&COVERED));
    framebind_host_destroy(host);
}

/// Only the app's own Rust code chooses. No export takes a choice, so nothing the shell hears from
/// outside can make one.
#[test]
fn no_export_takes_a_choice() {
    let header = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apple/FramebindHost/Sources/FramebindHostFFI/include/framebind_host.h"
    ));
    let exports = include_str!("../mod.rs");
    let takes = |line: &&str| {
        let declares = line.contains("extern \"C\" fn framebind_host_")
            || (line.contains(" framebind_host_") && line.trim_end().ends_with(");"));
        declares && !line.trim_start().starts_with('*') && line.contains("hid")
    };
    for (name, text) in [("the header", header), ("the exports", exports)] {
        assert!(text.contains("framebind_host_set_captured("), "{name}");
        assert_eq!(text.lines().find(takes), None, "{name}");
        assert!(!text.contains("hide_in_capture."), "{name}");
    }
}
