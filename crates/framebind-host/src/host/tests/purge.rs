//! The wipe on the move to the background, the frame block while there, and the purge the
//! host sends its render thread, for the background and for a lock made in app code.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use crate::testing::{Call, heap};
use framebind_core::testing::AppCounts;
use framebind_core::{Rgba, UiSender, Visual, effect, ui_channel, wipe_sensitive};
use framebind_render::backend::MAX_PURGE_PRESENTS;

const SHOWN: Rgba = Rgba(250, 250, 250, 255);
const AWAY: Rgba = Rgba(20, 20, 20, 255);
const LOCK: Rgba = Rgba(30, 60, 90, 255);

/// What a test app's root hands out: whether it shows the lock screen, and a channel whose
/// values lock the app and ask for the wipe, as a timed sign-out from a plugin event would.
#[derive(Clone)]
struct Handles {
    locked: Signal<bool>,
    lock: UiSender<()>,
}

type Made = Rc<RefCell<Option<Handles>>>;

/// An app with a line of text on a background that follows `Env::foreground` (`SHOWN`, or
/// `AWAY` once it left the screen), so the move to the background draws a frame. While
/// `locked` it shows the lock screen instead: other text on `LOCK`. With `wipe_on_leave`, an
/// effect asks for the wipe as the app leaves the screen.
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

/// A host of `config` on a fake that keeps its scenes as Vulkan does, after its first frame.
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

/// A [`vault`] host after its first frame, and the app's handles.
fn vault_host(config: impl FnOnce(&Made) -> AppConfig) -> (TestHost, Probe, Handles) {
    let made = Made::default();
    let (host, probe) = drawn(config(&made));
    let handles = made.borrow().clone().expect("built");
    (host, probe, handles)
}

fn plain(made: &Made) -> AppConfig {
    vault(made, false)
}

/// Waits until `n` purges in all have reached the fake.
fn wait_for_purges(probe: &Probe, n: usize) {
    while purges(&probe.calls.lock().expect("calls lock")).len() < n {
        probe.called.recv_timeout(WAIT).expect("the purge came");
    }
}

/// Waits for `n` purges in all to reach the fake (a stop drops a purge still waiting), stops
/// the render thread (which joins it), and returns every call the fake saw after its first
/// frame.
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

/// The move to the background, and its masked frame (on `AWAY`).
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

/// The purges the host has handed to its render thread so far.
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

/// Steps (1) to (5) of the move: the masked frame first, then the wipe of the app's caches,
/// then one purge carrying the atlas clear, with every present and nothing kept.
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

/// Step (4): the scenes the render thread handed back before the move, which hold the glyph
/// instances of what was shown, are overwritten as they go.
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

/// Step (6): a frame asked for in the background draws nothing, wants no next one, and
/// touches no heap; no deadline is reported, not even for a timer.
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

/// Exactly one purge per move to the background: a second `onStop` without an `onStart`
/// sends none, and an app effect that asks for the wipe as the app leaves the screen adds no
/// lock purge after the masked frame.
#[test]
fn one_purge_reaches_the_renderer_per_move() {
    for wipe_on_leave in [false, true] {
        let (mut host, probe, _) = vault_host(|made| vault(made, wipe_on_leave));
        host.foreground(false);
        host.foreground(false);
        assert_eq!(handed(&host), 1, "one move");
        // The move's masked frame and purge reach the fake before the return: a frame handed
        // over while they wait replaces the masked frame and takes the purge's atlas clear.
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

/// The opt-out: the move to the background still masks and draws, but wipes nothing, sends
/// no purge and blocks no frame.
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

/// On return the text is laid out again from the wiped caches and drawn, every glyph from an
/// upload after the clear; then the app rests.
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

/// Plugin work still reaches the app in the background: a value's handler runs (the timed
/// sign-out's path) with frames blocked and the surface alive. The wipe it asks for runs, and
/// its purge is not sent on the return: the renderer holds nothing drawn since the
/// background's purge.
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

/// A lock made in app code: the purge follows the lock screen's frame, presents it again into
/// the other swapchain images and keeps its scene; its uploads went with the frame.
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

/// The accessibility build after the lock screen's frame panics: that frame's purge goes all the same, once.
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

/// The lock screen's own frame is lost, and the one after it: an empty page takes the vault's place at once,
/// in every image of the window, and the lock screen comes with the first frame that can be drawn.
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

/// The purge clears no atlas: the frames after a lock still find every glyph of the lock
/// screen in what was uploaded since the wipe's clear.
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

/// With no surface the wipe still runs; no renderer gets a purge, and the next surface's
/// first frame purges nothing.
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

/// [`vault`]'s config with an effect that panics as the app leaves the screen, as an app's
/// auto-lock may.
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

/// A panic of an app's effect on the move to the background skips none of its steps: the masked
/// frame, the wipe, one purge and the frame block. Then the panic goes on.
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

/// The masked frame itself panics (a timer it fires): the wipe, the purge and the block still come.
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

/// An app that keeps its text still gets its masked frame, and its frames go on.
#[test]
fn a_panic_on_leaving_with_kept_text_still_masks() {
    let (mut host, probe, _) = vault_host(|made| panics_on_leave(made).keep_text_in_background());
    let left = catch_unwind(AssertUnwindSafe(|| host.foreground(false)));
    assert!(left.is_err());
    let masked = probe.drawn.recv_timeout(WAIT).expect("the masked frame");
    assert_eq!(masked.clear, AWAY);
    assert!(host.core.frames_come());
}

/// The masked frame drawn once more lays the text out again: a panic after it skips no wipe, and the
/// frames stay blocked.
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
