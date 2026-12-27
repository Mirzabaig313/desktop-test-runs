//! The move to the background: the shell's call returns once the render thread has run the purge, since
//! an iPhone refuses the app's GPU work after it. On an iPhone the call also lets go of the layer
//! (`framebind_host_enter_background`); a Mac Catalyst window keeps it (`framebind_host_foreground`).

use std::rc::Rc;
use std::time::{Duration, Instant};

use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_core::effect;
use framebind_host::AppConfig;
use framebind_host::testing::Call;

use super::*;
use crate::codes::{
    COVER_ATTACH, COVER_EVENT_ACTIVE, COVER_EVENT_BACKGROUND, COVER_EVENT_FRAME,
    COVER_EVENT_INACTIVE, COVER_UP,
};

/// A host that logs to `recorder`, drawing into `fake`.
pub(super) fn host_into(fake: FakeBackend) -> i64 {
    let host = new_host();
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    host
}

fn purges(probe: &Probe) -> usize {
    let calls = probe.calls.lock().expect("calls lock");
    calls
        .iter()
        .filter(|call| matches!(call, Call::Purge { .. }))
        .count()
}

#[test]
fn the_background_returns_after_its_purge() {
    take_lines();
    let (fake, probe) = FakeBackend::new();
    let host = host_into(fake);
    framebind_host_frame(host, FRAME_NS);
    host_of(host)
        .expect("a live host")
        .foreground_waiting(false, Some(WAIT));
    assert_eq!(purges(&probe), 1, "run, not only sent");
    assert!(!lines_of(LOG_INFO).contains(&"background_purge=late".to_owned()));
    framebind_host_destroy(host);
}

#[test]
fn a_late_background_purge_is_not_waited_out() {
    take_lines();
    let (fake, probe) = FakeBackend::new();
    let host = host_into(fake.gated());
    framebind_host_frame(host, FRAME_NS);
    probe.entered.recv_timeout(WAIT).expect("the draw started");
    // The render thread is held in its draw, so the purge cannot run.
    host_of(host)
        .expect("a live host")
        .foreground_waiting(false, Some(std::time::Duration::ZERO));
    assert_eq!(purges(&probe), 0);
    assert!(lines_of(LOG_INFO).contains(&"background_purge=late".to_owned()));
    probe.go.send(()).expect("release the draw");
    framebind_host_destroy(host);
}

/// An app's effect that panics as the app leaves the screen, its auto-lock for example, does not
/// skip the purge or the wait for it: the system refuses the GPU work after the call.
#[test]
fn a_panic_on_leaving_still_waits_for_the_purge() {
    take_lines();
    let (fake, probe) = FakeBackend::new();
    let config = AppConfig::new(|| {
        |cx: &mut BuildCx| {
            let foreground = cx.env().foreground;
            effect(move || assert!(foreground.get(), "the app's own panic"));
            cx.element()
        }
    });
    let host = new_host_of(config, record);
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    framebind_host_frame(host, FRAME_NS);
    let left = catch_unwind(AssertUnwindSafe(|| {
        host_of(host)
            .expect("a live host")
            .foreground_waiting(false, Some(WAIT));
    }));
    assert!(left.is_err(), "the entry's guard still sees it");
    assert_eq!(purges(&probe), 1, "run, not only sent");
    framebind_host_destroy(host);
}

fn was_dropped(probe: &Probe) -> bool {
    probe.was_dropped.load(std::sync::atomic::Ordering::SeqCst)
}

fn draws(probe: &Probe) -> usize {
    let calls = probe.calls.lock().expect("calls lock");
    calls
        .iter()
        .filter(|call| matches!(call, Call::Draw { .. }))
        .count()
}

#[test]
fn entering_the_background_purges_then_detaches() {
    let (fake, probe) = FakeBackend::new();
    let host = host_into(fake);
    framebind_host_frame(host, FRAME_NS);
    assert!(framebind_host_enter_background(host), "nothing to cover");
    assert_eq!(purges(&probe), 1);
    assert!(was_dropped(&probe), "the renderer is gone at the return");
    assert_eq!(framebind_host_presented_frames(host), u64::MAX, "no layer");
    framebind_host_destroy(host);
}

#[test]
fn a_hidden_catalyst_window_keeps_its_layer() {
    let (fake, probe) = FakeBackend::new();
    let host = host_into(fake);
    framebind_host_frame(host, FRAME_NS);
    framebind_host_foreground(host, false);
    assert!(!was_dropped(&probe));
    framebind_host_foreground(host, true);
    assert!(framebind_host_resize(host, 500, 400), "still attached");
    framebind_host_destroy(host);
}

/// Every call the shell can make while the app is in the background: none draws, and none
/// attaches a layer again.
#[test]
fn nothing_draws_before_the_return() {
    let (fake, probe) = FakeBackend::new();
    let host = host_into(fake);
    framebind_host_frame(host, FRAME_NS);
    assert!(framebind_host_enter_background(host));
    let (handed, drawn) = (framebind_host_submitted_frames(host), draws(&probe));
    let layer = layer();
    // SAFETY: `layer` is a live `CAMetalLayer` in no window, kept past every call that uses it.
    let attached = unsafe { framebind_host_attach_layer(host, as_ptr(&layer), 400, 400) };
    assert!(!attached, "a layout in the background attaches nothing");
    assert!(!framebind_host_resize(host, 500, 400));
    framebind_host_config(host, SCALE, 1.0, 0, true);
    framebind_host_insets(host, 0, 60, 0, 30);
    assert!(!framebind_host_deliver(host));
    assert!(!framebind_host_frame(host, 2 * FRAME_NS));
    assert_eq!(framebind_host_next_deadline_ns(host), -1);
    assert_eq!(framebind_host_submitted_frames(host), handed);
    assert_eq!(draws(&probe), drawn);
    framebind_host_destroy(host);
}

#[test]
fn the_return_draws_into_a_new_renderer() {
    let (fake, _probe) = FakeBackend::new();
    let host = host_into(fake);
    framebind_host_frame(host, FRAME_NS);
    assert!(framebind_host_enter_background(host));
    framebind_host_foreground(host, true);
    let handed = framebind_host_submitted_frames(host);
    let (fake, probe) = FakeBackend::new();
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    framebind_host_frame(host, 2 * FRAME_NS);
    assert_eq!(framebind_host_submitted_frames(host), handed + 1);
    let first = probe.drawn.recv_timeout(WAIT).expect("a frame");
    assert!(first.glyphs > 0, "the page shows");
    assert_eq!(first.missing_glyphs, 0, "drawn from what was sent since");
    framebind_host_destroy(host);
}

/// The app is covered for a moment (a system dialog, the app switcher opened and closed): the
/// shell cancels the touches and nothing else, and the frames go on.
#[test]
fn a_short_trip_keeps_the_layer() {
    let (fake, probe) = FakeBackend::new();
    let host = host_into(fake);
    framebind_host_frame(host, FRAME_NS);
    framebind_host_cancel_touches(host, FRAME_NS);
    let handed = framebind_host_submitted_frames(host);
    assert!(framebind_host_resize(host, 500, 400));
    framebind_host_frame(host, 2 * FRAME_NS);
    assert!(framebind_host_submitted_frames(host) > handed);
    assert!(!was_dropped(&probe));
    assert_eq!(purges(&probe), 0);
    framebind_host_destroy(host);
}

#[test]
fn a_scene_can_end_in_the_background() {
    let (fake, probe) = FakeBackend::new();
    let host = host_into(fake);
    framebind_host_frame(host, FRAME_NS);
    assert!(framebind_host_enter_background(host));
    let drawn = draws(&probe);
    framebind_host_destroy(host);
    assert_eq!(draws(&probe), drawn);
    assert_eq!(probe.dropped.try_iter().count(), 1, "dropped once");
    assert!(!framebind_host_enter_background(host), "an ended handle");
}

#[test]
fn a_masked_frame_not_completed_is_answered() {
    let (mut fake, _probe) = FakeBackend::new();
    fake.unpresented = u32::MAX;
    let host = host_into(fake);
    framebind_host_frame(host, FRAME_NS);
    assert!(!framebind_host_enter_background(host), "cover the layer");
    framebind_host_destroy(host);
}

/// A second renderer for `host`, back on the screen, after one frame.
pub(super) fn returned(host: i64, fake: FakeBackend) {
    framebind_host_foreground(host, true);
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    framebind_host_frame(host, 2 * FRAME_NS);
}

/// The whole trip through the exports: up at the first move, and off when the scene is active again, on
/// a layer of its own that no frame has to reach first.
#[test]
fn the_cover_goes_when_active_again() {
    let (fake, _old) = FakeBackend::new();
    let host = host_into(fake);
    framebind_host_frame(host, FRAME_NS);
    assert_eq!(framebind_host_cover(host, COVER_EVENT_FRAME, true), 0);
    for event in [COVER_EVENT_INACTIVE, COVER_EVENT_BACKGROUND] {
        assert_eq!(framebind_host_cover(host, event, true), COVER_UP);
    }
    assert!(framebind_host_enter_background(host));
    let (fake, _new) = FakeBackend::new();
    returned(host, fake);
    let inactive = framebind_host_cover(host, COVER_EVENT_FRAME, true);
    assert_eq!(inactive, COVER_UP, "a frame alone does not take it off");
    assert_eq!(framebind_host_cover(host, COVER_EVENT_ACTIVE, true), 0);
    framebind_host_destroy(host);
    let ended = framebind_host_cover(host, COVER_EVENT_FRAME, true);
    assert_eq!(ended, COVER_UP);
}

/// The first frame of the return was refused: the frames go on until the renderer finds out and stops,
/// and the shell is asked once for a new one.
#[test]
fn a_refused_return_asks_for_a_renderer() {
    let (fake, _old) = FakeBackend::new();
    let host = host_into(fake);
    framebind_host_frame(host, FRAME_NS);
    framebind_host_cover(host, COVER_EVENT_BACKGROUND, true);
    assert!(framebind_host_enter_background(host));
    let (mut fake, _probe) = FakeBackend::new();
    fake.results = vec![
        Ok(()),
        Ok(()),
        Err(framebind_render::backend::RenderError::SurfaceLost),
    ];
    returned(host, fake);
    assert_eq!(framebind_host_cover(host, COVER_EVENT_ACTIVE, true), 0);
    let started = std::time::Instant::now();
    let mut now = 2 * FRAME_NS;
    while framebind_host_frame(host, now) {
        assert!(started.elapsed() < WAIT, "the frames end");
        now += 1;
        std::thread::yield_now();
    }
    let answer = || framebind_host_cover(host, COVER_EVENT_FRAME, true);
    assert_eq!(answer(), COVER_ATTACH);
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Err(framebind_render::backend::RenderError::SurfaceLost)];
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    framebind_host_frame(host, now);
    probe.dropped.recv_timeout(WAIT).expect("it stopped too");
    assert_eq!(answer(), 0, "one try for each time it is active");
    framebind_host_destroy(host);
}

/// Metal did not start: the shell is asked for one more attach in each activation, and not before the
/// first attach was made.
#[test]
fn a_failed_attach_is_tried_once_more() {
    let host = new_host();
    let active = || framebind_host_cover(host, COVER_EVENT_ACTIVE, true);
    let answer = || framebind_host_cover(host, COVER_EVENT_FRAME, true);
    assert_eq!(active(), 0, "no layout came yet");
    let object = NSObject::new();
    // SAFETY: `object` is a live Objective-C object; the backend checks its class first.
    let fails = || !unsafe { framebind_host_attach_layer(host, as_ptr(&object), 64, 64) };
    assert!(fails());
    assert_eq!(answer(), COVER_ATTACH);
    assert!(fails());
    assert_eq!(answer(), 0);
    assert_eq!(active(), COVER_ATTACH);
    framebind_host_destroy(host);
}

/// Where the page of [`one_line`] leaves its signal.
type Hand = std::rc::Rc<Cell<Option<Signal<bool>>>>;

/// An app of one line of text, sensitive while its signal says so.
fn one_line() -> (AppConfig, Hand) {
    let hand = Hand::default();
    let kept = hand.clone();
    let app = move || {
        let secret = signal(false);
        kept.set(Some(secret));
        move |cx: &mut BuildCx| {
            cx.text(
                || "kumquat".to_owned(),
                move || {
                    let style = TextStyle::new(16.0).with_sensitive(secret.get());
                    (style, Rgba(0, 0, 0, 255))
                },
            )
        }
    };
    (AppConfig::new(app), hand)
}

/// The opt-out, with a secret on the page when it leaves, with one shown in the turn it leaves in, and
/// with none: the answer at the event, then the one of the move.
#[test]
fn an_opt_out_covers_a_secret() {
    for (drawn, late, at_event, moved) in [
        (true, false, COVER_UP, false),
        (false, true, 0, false),
        (false, false, 0, true),
    ] {
        let (config, hand) = one_line();
        let host = new_host_of(config, record);
        let secret = hand.get().expect("the page is built");
        let set = |on: bool| {
            let mut held = host_of(host).expect("a live host");
            held.core_mut().app_mut().update(|| secret.set(on));
        };
        let (fake, _probe) = FakeBackend::new();
        host_of(host)
            .expect("a live host")
            .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
        set(drawn);
        framebind_host_frame(host, FRAME_NS);
        let tell = |event| framebind_host_cover(host, event, false);
        assert_eq!(tell(COVER_EVENT_INACTIVE), 0, "the page stays in sight");
        set(drawn || late);
        assert_eq!(tell(COVER_EVENT_BACKGROUND), at_event);
        assert_eq!(framebind_host_enter_background(host), moved);
        let up = if moved { 0 } else { COVER_UP };
        assert_eq!(tell(COVER_EVENT_FRAME), up);
        let (fake, _probe) = FakeBackend::new();
        returned(host, fake);
        assert_eq!(tell(COVER_EVENT_FRAME), 0);
        framebind_host_destroy(host);
    }
}

/// A page of [`one_line`] with its secret on the screen, drawn into `fake`: the host and the signal.
fn secret_on_screen(config: AppConfig, hand: &Hand, fake: FakeBackend) -> (i64, Signal<bool>) {
    let host = new_host_of(config, record);
    let secret = hand.get().expect("the page is built");
    host_of(host)
        .expect("a live host")
        .attach_backend(Size { w: 400, h: 400 }, Box::new(fake));
    app_update(host, || secret.set(true));
    framebind_host_frame(host, FRAME_NS);
    assert_eq!(framebind_host_cover(host, COVER_EVENT_FRAME, false), 0);
    (host, secret)
}

pub(super) fn app_update(host: i64, change: impl FnOnce()) {
    let mut held = host_of(host).expect("a live host");
    held.core_mut().app_mut().update(change);
}

/// The cover's clock reads `by` more from now on.
pub(super) fn time_goes_by(host: i64, by: Duration) {
    let mut held = host_of(host).expect("a live host");
    held.started = held.started.checked_sub(by).expect("the Mac runs longer");
}

pub(super) fn wait_until_committed(host: i64) {
    let started = Instant::now();
    while framebind_host_presented_frames(host) < framebind_host_submitted_frames(host) {
        assert!(started.elapsed() < WAIT, "the frame is committed");
        std::thread::yield_now();
    }
}

/// The secret goes and the app leaves: at once, later, or later with the frame that hid it still held.
#[test]
fn a_secret_hidden_a_moment_ago_covers_despite_the_opt_out() {
    for (later, held, up) in [
        (false, false, COVER_UP),
        (true, false, 0),
        (true, true, COVER_UP),
    ] {
        let (config, hand) = one_line();
        let (fake, probe) = FakeBackend::new();
        let (host, secret) = secret_on_screen(config, &hand, fake.gated());
        // The fake holds its first draw alone: while it does, the frame without the secret waits behind it.
        if !held {
            probe.go.send(()).expect("the first draw goes on");
            wait_until_committed(host);
        }
        app_update(host, || secret.set(false));
        framebind_host_frame(host, 2 * FRAME_NS);
        if !held {
            wait_until_committed(host);
        }
        let tell = |event| framebind_host_cover(host, event, false);
        assert_eq!(tell(COVER_EVENT_FRAME), 0, "in sight");
        if later {
            time_goes_by(host, 2 * crate::cover::LINGERS);
        }
        assert_eq!(tell(COVER_EVENT_INACTIVE), 0, "in sight");
        assert_eq!(tell(COVER_EVENT_BACKGROUND), up);
        // The held draw goes on, so the masked frame gets its turn.
        let _ = probe.go.send(());
        assert_eq!(framebind_host_enter_background(host), up == 0);
        framebind_host_destroy(host);
    }
}

/// A page with a line that is sensitive while its signal says so, over a box whose hover handler panics as
/// the pointer leaves it: the box moves away when the secret goes.
fn failing_hover() -> (AppConfig, Hand) {
    let hand = Hand::default();
    let kept = Rc::clone(&hand);
    let app = move || {
        let secret = signal(false);
        kept.set(Some(secret));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let style = move || {
                let style = TextStyle::new(16.0).with_sensitive(secret.get());
                (style, Rgba(0, 0, 0, 255))
            };
            let line = cx.text(|| "kumquat".to_owned(), style);
            let item = cx.element();
            cx.bind_layout(item, move || LayoutStyle {
                position: Position::Absolute,
                inset: Offsets {
                    start: Some(0.0),
                    top: Some(if secret.get() { 0.0 } else { 100.0 }),
                    ..Offsets::default()
                },
                width: Dimension::Dp(50.0),
                height: Dimension::Dp(50.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(item, || Visual::default().background(Rgba(9, 9, 9, 255)));
            cx.on_hover_change(item, |inside| assert!(inside, "the handler fails"));
            cx.set_children(root, &[line, item]);
            root
        }
    };
    (AppConfig::new(app), hand)
}

/// The frame without the secret is lost to a panic after its paint. The glass shows the secret, so the
/// background is covered however late the app leaves; and the shell is told of a frame to draw.
#[test]
fn a_lost_frame_hides_no_secret_from_the_cover() {
    for drawn_again in [false, true] {
        let (config, hand) = failing_hover();
        let (fake, _probe) = FakeBackend::new();
        let (host, secret) = secret_on_screen(config, &hand, fake);
        framebind_host_hover(host, 10.0, 10.0, FRAME_NS);
        app_update(host, || secret.set(false));
        let handed = framebind_host_submitted_frames(host);
        assert!(!framebind_host_frame(host, 2 * FRAME_NS), "it panics");
        assert_eq!(framebind_host_submitted_frames(host), handed, "lost");
        let tell = |event| framebind_host_cover(host, event, false);
        assert_eq!(tell(COVER_EVENT_FRAME), 0);
        assert!(framebind_host_next_deadline_ns(host) >= 0, "due again");
        if drawn_again {
            framebind_host_frame(host, 3 * FRAME_NS);
            assert_eq!(framebind_host_submitted_frames(host), handed + 1);
            assert_eq!(tell(COVER_EVENT_FRAME), 0);
        }
        wait_until_committed(host);
        time_goes_by(host, 2 * crate::cover::LINGERS);
        assert_eq!(tell(COVER_EVENT_INACTIVE), 0);
        let up = if drawn_again { 0 } else { COVER_UP };
        assert_eq!(tell(COVER_EVENT_BACKGROUND), up);
        assert_eq!(framebind_host_enter_background(host), drawn_again);
        framebind_host_destroy(host);
    }
}

#[test]
fn an_opt_out_still_covers_an_unmasked_frame() {
    for (skipped, up) in [(0, 0), (u32::MAX, COVER_UP)] {
        let (mut fake, _probe) = FakeBackend::new();
        fake.unpresented = skipped;
        let host = host_into(fake);
        framebind_host_frame(host, FRAME_NS);
        let event = COVER_EVENT_BACKGROUND;
        assert_eq!(framebind_host_cover(host, event, false), 0);
        assert_eq!(framebind_host_enter_background(host), up == 0);
        assert_eq!(framebind_host_cover(host, event, false), up);
        // The return is on a fresh layer, which holds no old frame.
        let (fake, _probe) = FakeBackend::new();
        returned(host, fake);
        assert_eq!(framebind_host_cover(host, COVER_EVENT_FRAME, false), 0);
        framebind_host_destroy(host);
    }
}
