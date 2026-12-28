use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use crate::testing::{Call, heap};
use framebind_core::testing::AppCounts;
use framebind_core::{Rgba, UiSender, Visual, effect, ui_channel, wipe_sensitive};
use framebind_render::backend::MAX_PURGE_PRESENTS;

const SHOWN: Rgba = Rgba(250, 250, 250, 255);
const AWAY: Rgba = Rgba(20, 20, 20, 255);
const LOCK: Rgba = Rgba(30, 60, 90, 255);

/// `locked` shows the lock screen. The channel locks the app and asks for a wipe, as a timed
/// sign-out would.
#[derive(Clone)]
struct Handles {
    locked: Signal<bool>,
    lock: UiSender<()>,
}

type Made = Rc<RefCell<Option<Handles>>>;

/// An app with a line of text on `SHOWN`, on `AWAY` in the background, and on `LOCK` while locked.
/// With `wipe_on_leave` it asks for a wipe as it leaves the screen.
fn vault(made: &Made, wipe_on_leave: bool) -> AppConfig {
    let made = Rc::clone(made);
    AppConfig::new(move || {
        let locked = signal(false);
        let lock = ui_channel(move |()| {
            locked.set(true);
            wipe_sensitive();
        });
        *made.borrow_mut() = Some(Handles { locked, lock });
        move |cx: &mut BuildCx| -> ElementId {
            let foreground = cx.env().foreground;
            if wipe_on_leave {
                effect(move || {
                    if !foreground.get() {
                        wipe_sensitive();
                    }
                });
            }
            let root = cx.element();
            cx.bind_visual(root, move || {
                let background = match (locked.get(), foreground.get()) {
                    (true, _) => LOCK,
                    (false, true) => SHOWN,
                    (false, false) => AWAY,
                };
                Visual::default().background(background)
            });
            let text = framebind_widgets::text(move || {
                if locked.get() {
                    "Locked".to_owned()
                } else {
                    "Account number 1234".to_owned()
                }
            })
            .build(cx);
            cx.set_children(root, &[text]);
            root
        }
    })
}

fn drawn(config: AppConfig) -> (TestHost, Probe) {
    let (mut host, _) = host_with(config);
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    let (_, d) = draw(&mut host, &probe, 0);
    assert!(d.glyphs > 0, "the text shows");
    (host, probe)
}

fn vault_host(config: impl FnOnce(&Made) -> AppConfig) -> (TestHost, Probe, Handles) {
    let made = Made::default();
    let (host, probe) = drawn(config(&made));
    let handles = made.borrow().clone().expect("built");
    (host, probe, handles)
}

fn plain(made: &Made) -> AppConfig {
    vault(made, false)
}

fn wait_for_purges(probe: &Probe, n: usize) {
    while purges(&probe.calls.lock().expect("calls lock")).len() < n {
        probe.called.recv_timeout(WAIT).expect("the purge came");
    }
}

/// Waits for `n` purges, stops the render thread, and returns the calls after the first frame.
/// Stopping earlier would drop a waiting purge.
fn calls_after_first(host: &mut TestHost, probe: &Probe, n: usize) -> Vec<Call> {
    wait_for_purges(probe, n);
    host.detach();
    let mut calls = std::mem::take(&mut *probe.calls.lock().expect("calls lock"));
    assert!(
        matches!(calls.first(), Some(Call::Draw { clear, .. }) if *clear == SHOWN),
        "the first frame: {calls:?}"
    );
    calls.remove(0);
    calls
}

fn leave(host: &mut TestHost, probe: &Probe) {
    host.foreground(false);
    let masked = probe.drawn.recv_timeout(WAIT).expect("the masked frame");
    assert_eq!(masked.clear, AWAY);
}

fn is_background_purge(call: &Call) -> bool {
    matches!(
        call,
        Call::Purge { presents, keep_last: false, uploads }
            if *presents == MAX_PURGE_PRESENTS && uploads.contains(&TextureUpload::Clear)
    )
}

pub(super) fn handed(host: &TestHost) -> u64 {
    host.core
        .render
        .as_ref()
        .map_or(0, RenderThread::purges_taken)
}

fn purges(calls: &[Call]) -> Vec<&Call> {
    calls
        .iter()
        .filter(|c| matches!(c, Call::Purge { .. }))
        .collect()
}

#[test]
fn background_draws_the_masked_frame_then_purges() {
    let (mut host, probe, _) = vault_host(plain);
    assert!(host.core.app.text_painter_mut().cached_paragraphs() > 0);
    host.foreground(false);
    assert_eq!(
        host.core.app.text_painter_mut().cached_paragraphs(),
        0,
        "wiped"
    );
    assert_eq!(handed(&host), 1);
    let calls = calls_after_first(&mut host, &probe, 1);
    assert!(
        matches!(calls.as_slice(), [Call::Draw { clear, .. }, purge]
            if *clear == AWAY && is_background_purge(purge)),
        "{calls:?}"
    );
}

/// They hold the glyphs of what was shown.
#[test]
fn background_wipes_the_scenes_handed_back() {
    let (mut host, probe, _) = vault_host(plain);
    host.core.app.repaint_all();
    draw(&mut host, &probe, 1);
    leave(&mut host, &probe);
    let wipes = host
        .core
        .render
        .as_ref()
        .map_or(0, RenderThread::scene_wipes);
    assert!(wipes >= 1, "the waiting spare: {wipes}");
}

#[test]
fn a_background_frame_draws_nothing_off_the_heap() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let (mut host, probe, handles) = vault_host(plain);
    host.foreground(false);
    host.core.app.update(|| {
        handles.locked.set(true);
        framebind_core::after(10, || {});
    });
    let submitted = host.submitted_frames();
    let mut wanted = true;
    let (ui, _) = heap::measure(|| wanted = host.frame(FRAME_NS));
    assert_eq!(ui, 0, "UI-thread heap operations");
    assert!(!wanted, "no next frame");
    assert_eq!(host.submitted_frames(), submitted, "nothing handed over");
    assert_eq!(host.next_deadline_ns(), None, "no deadline");
    assert!(
        host.core
            .render
            .as_ref()
            .is_some_and(RenderThread::is_drawing),
        "the surface lives"
    );
    let calls = calls_after_first(&mut host, &probe, 1);
    assert_eq!(calls.len(), 2, "the masked frame and the purge: {calls:?}");
}

#[test]
fn one_purge_reaches_the_renderer_per_move() {
    for wipe_on_leave in [false, true] {
        let (mut host, probe, _) = vault_host(|made| vault(made, wipe_on_leave));
        host.foreground(false);
        host.foreground(false);
        assert_eq!(handed(&host), 1, "one move");
        // A frame handed over earlier would replace the masked one and take the purge's atlas
        // clear.
        wait_for_purges(&probe, 1);
        host.foreground(true);
        draw(&mut host, &probe, 1);
        host.foreground(false);
        assert_eq!(handed(&host), 2, "two moves");
        let calls = calls_after_first(&mut host, &probe, 2);
        let purges = purges(&calls);
        assert_eq!(purges.len(), 2, "two moves: {calls:?}");
        assert!(purges.iter().all(|p| is_background_purge(p)), "{purges:?}");
    }
}

#[test]
fn keep_text_in_background_wipes_and_blocks_nothing() {
    let (mut host, probe, handles) = vault_host(|made| plain(made).keep_text_in_background());
    leave(&mut host, &probe);
    assert!(
        host.core.app.text_painter_mut().cached_paragraphs() > 0,
        "the text is kept"
    );
    host.core.app.update(|| handles.locked.set(true));
    let (_, d) = draw(&mut host, &probe, 1);
    assert_eq!(d.clear, LOCK, "a frame in the background draws");
    assert_eq!(handed(&host), 0, "no purge");
}

#[test]
fn return_lays_the_text_out_again_and_draws() {
    let (mut host, probe, _) = vault_host(plain);
    leave(&mut host, &probe);
    let measured = AppCounts::of(&host.core.app).measure_calls;
    host.foreground(true);
    let (wanted, d) = draw(&mut host, &probe, 1);
    assert_eq!(d.clear, SHOWN);
    assert!(d.glyphs > 0);
    assert_eq!(d.missing_glyphs, 0, "every glyph uploaded since the clear");
    assert!(
        AppCounts::of(&host.core.app).measure_calls > measured,
        "laid out again"
    );
    assert!(!wanted && !host.frame(2 * FRAME_NS), "then at rest");
    assert_eq!(host.next_deadline_ns(), None);
}

/// The value's handler asks for a wipe, as a timed sign-out does. Its purge is not needed on the
/// return.
#[test]
fn a_background_delivery_runs_with_frames_blocked() {
    let (mut host, probe, handles) = vault_host(plain);
    leave(&mut host, &probe);
    handles.lock.send(()).expect("queued");
    assert!(host.deliver_plugin(), "the handler ran");
    assert!(host.core.app.update(|| handles.locked.get_untracked()));
    assert!(!host.frame(FRAME_NS), "frames stay blocked");
    assert!(
        host.core
            .render
            .as_ref()
            .is_some_and(RenderThread::is_drawing)
    );
    host.foreground(true);
    let (_, d) = draw(&mut host, &probe, 2);
    assert_eq!(d.clear, LOCK, "the change is painted on return");
    assert_eq!(handed(&host), 1, "the background's only");
}

#[test]
fn a_lock_purges_after_its_frame_and_keeps_it() {
    let (mut host, probe, handles) = vault_host(plain);
    host.core.app.update(|| {
        handles.locked.set(true);
        wipe_sensitive();
    });
    let (_, d) = draw(&mut host, &probe, 1);
    assert_eq!(d.clear, LOCK);
    assert_eq!(handed(&host), 1);
    let calls = calls_after_first(&mut host, &probe, 1);
    assert!(
        matches!(calls.as_slice(), [Call::Draw { clear, .. }, Call::Purge { uploads, presents, keep_last: true }]
            if *clear == LOCK && uploads.is_empty() && *presents == MAX_PURGE_PRESENTS),
        "{calls:?}"
    );
}

#[test]
fn a_panic_after_the_lock_s_frame_keeps_no_purge_back() {
    let (mut host, probe, handles) = vault_host(plain);
    host.core.app.update(|| {
        handles.locked.set(true);
        wipe_sensitive();
    });
    let mut sync = PanickingSync::default();
    let framed = catch_unwind(AssertUnwindSafe(|| host.core.frame(FRAME_NS, &mut sync)));
    assert!(framed.is_err(), "the panic goes on");
    assert_eq!(handed(&host), 1, "sent with the lock screen's frame");
    assert_eq!(sync.forgets, 1, "the adapter's old tree is gone");
    host.frame(2 * FRAME_NS);
    let calls = calls_after_first(&mut host, &probe, 1);
    assert!(
        matches!(calls.as_slice(), [Call::Draw { clear, .. }, Call::Purge { presents, keep_last: true, .. }]
            if *clear == LOCK && *presents == MAX_PURGE_PRESENTS),
        "{calls:?}"
    );
}

/// An empty page takes its place in every image of the window.
#[test]
fn a_lost_lock_screen_leaves_no_page_of_before() {
    let (mut host, probe, handles) = vault_host(plain);
    host.core.app.update(|| {
        handles.locked.set(true);
        wipe_sensitive();
    });
    for n in 1..3 {
        host.core.app.update(|| {
            framebind_core::after(0, || panic!("the app's own panic"));
        });
        let framed = catch_unwind(AssertUnwindSafe(|| host.frame(n * FRAME_NS)));
        assert!(framed.is_err(), "the panic goes on");
        assert_eq!(handed(&host), 1, "one purge, for the empty page");
        assert_eq!(host.submitted_frames(), 2, "one empty page");
    }
    let blank = probe.drawn.recv_timeout(WAIT).expect("the empty page");
    assert_eq!((blank.clear, blank.glyphs), (SHOWN, 0));
    wait_for_purges(&probe, 1);
    let (_, d) = draw(&mut host, &probe, 3);
    assert_eq!(d.clear, LOCK);
    assert!(d.glyphs > 0 && d.missing_glyphs == 0);
    let calls = calls_after_first(&mut host, &probe, 1);
    assert!(
        matches!(calls.as_slice(), [Call::Draw { clear: page, .. }, Call::Purge { presents, keep_last: true, .. }, Call::Draw { clear, .. }]
            if *page == SHOWN && *clear == LOCK && *presents == MAX_PURGE_PRESENTS),
        "{calls:?}"
    );
}

#[test]
fn frames_after_a_lock_purge_find_their_glyphs() {
    let (mut host, probe, handles) = vault_host(plain);
    host.core.app.update(|| {
        handles.locked.set(true);
        wipe_sensitive();
    });
    let (_, lock) = draw(&mut host, &probe, 1);
    assert!(lock.glyphs > 0);
    assert_eq!(lock.missing_glyphs, 0);
    host.core.app.repaint_all();
    let (_, after) = draw(&mut host, &probe, 2);
    assert_eq!(after.glyphs, lock.glyphs);
    assert_eq!(
        after.missing_glyphs, 0,
        "no clear after the lock screen's glyphs"
    );
}

#[test]
fn without_a_surface_the_wipe_sends_no_purge() {
    let (mut host, first, _) = vault_host(plain);
    host.detach();
    host.foreground(false);
    assert_eq!(
        host.core.app.text_painter_mut().cached_paragraphs(),
        0,
        "wiped"
    );
    assert!(!host.core.app.take_purge_request(), "the request was taken");
    let (fake, second) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    host.foreground(true);
    let (_, d) = draw(&mut host, &second, 1);
    assert!(d.glyphs > 0 && d.missing_glyphs == 0);
    assert_eq!(handed(&host), 0, "the new surface gets none");
    host.detach();
    assert_eq!(purges(&first.calls.lock().expect("calls")).len(), 0);
}

/// As an app's auto-lock might.
fn panics_on_leave(made: &Made) -> AppConfig {
    let made = Rc::clone(made);
    AppConfig::new(move || {
        let locked = signal(false);
        let lock = ui_channel(|()| {});
        *made.borrow_mut() = Some(Handles { locked, lock });
        move |cx: &mut BuildCx| -> ElementId {
            let foreground = cx.env().foreground;
            effect(move || assert!(foreground.get(), "the app's own panic"));
            let root = cx.element();
            cx.bind_visual(root, move || {
                let background = if foreground.get() { SHOWN } else { AWAY };
                Visual::default().background(background)
            });
            let text = framebind_widgets::text("Account number 1234").build(cx);
            cx.set_children(root, &[text]);
            root
        }
    })
}

#[test]
fn a_panic_on_leaving_skips_no_step_of_the_background() {
    let (mut host, probe, _) = vault_host(panics_on_leave);
    assert!(host.core.app.text_painter_mut().cached_paragraphs() > 0);
    let left = catch_unwind(AssertUnwindSafe(|| host.foreground(false)));
    assert!(left.is_err(), "the shell's guard still sees it");
    assert_eq!(
        host.core.app.text_painter_mut().cached_paragraphs(),
        0,
        "wiped"
    );
    assert!(!host.frame(FRAME_NS), "frames are blocked");
    assert_eq!(host.next_deadline_ns(), None);
    let calls = calls_after_first(&mut host, &probe, 1);
    assert!(
        matches!(calls.as_slice(), [Call::Draw { clear, .. }, purge]
            if *clear == AWAY && is_background_purge(purge)),
        "{calls:?}"
    );
}

/// A timer that the masked frame fires panics.
#[test]
fn a_panic_of_the_masked_frame_skips_no_wipe() {
    let (mut host, probe, _) = vault_host(plain);
    host.core.app.update(|| {
        framebind_core::after(0, || panic!("the app's own panic"));
    });
    let left = catch_unwind(AssertUnwindSafe(|| host.foreground(false)));
    assert!(left.is_err());
    assert_eq!(host.core.app.text_painter_mut().cached_paragraphs(), 0);
    assert!(!host.core.frames_come(), "frames are blocked");
    let calls = calls_after_first(&mut host, &probe, 1);
    assert!(
        matches!(calls.as_slice(), [purge] if is_background_purge(purge)),
        "{calls:?}"
    );
}

#[test]
fn a_panic_on_leaving_with_kept_text_still_masks() {
    let (mut host, probe, _) = vault_host(|made| panics_on_leave(made).keep_text_in_background());
    let left = catch_unwind(AssertUnwindSafe(|| host.foreground(false)));
    assert!(left.is_err());
    let masked = probe.drawn.recv_timeout(WAIT).expect("the masked frame");
    assert_eq!(masked.clear, AWAY);
    assert!(host.core.frames_come());
}

#[test]
fn a_panic_of_the_second_masked_frame_skips_no_wipe() {
    let (mut host, probe, _) = vault_host(plain);
    leave(&mut host, &probe);
    let mut sync = PanickingSync::default();
    let shown = catch_unwind(AssertUnwindSafe(|| host.core.show_masked_frame(&mut sync)));
    assert!(shown.is_err(), "the panic goes on");
    assert_eq!(host.submitted_frames(), 3, "the frame was drawn");
    assert_eq!(
        host.core.app.text_painter_mut().cached_paragraphs(),
        0,
        "wiped again"
    );
    assert_eq!(sync.forgets, 1);
    assert_eq!(handed(&host), 2, "a purge for each masked frame");
    assert!(!host.core.frames_come(), "frames are blocked");
    assert!(!host.frame(FRAME_NS));
    assert_eq!(host.submitted_frames(), 3);
}
